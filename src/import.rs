//! `pond import-memories`: save the notes of the user-level instruction files of other agents as pond memories.
//!
//! Gemini CLI and Qwen Code append what the user asks them to remember to `GEMINI.md` and `QWEN.md`, and a user
//! writes rules for Codex in `AGENTS.md`. Only the agent that owns a file reads it. After the import, each agent
//! with the pond MCP server finds these notes with the `memory` tool.
//!
//! It is a command of its own, not a step of `pond install`. Install runs again with each update, and it must
//! not put the text of the user into the memory store without a request. The import also needs the daemon with
//! its index open, which is not so in the first seconds after install.
//!
//! The import only reads the source files. Each section of a file becomes one memory with a name made from the
//! agent and the heading. The `remember` tool refuses a name that exists, so a second run saves nothing again.

use std::path::Path;

use serde_json::{Value, json};

use crate::remember::BODY_MAX;

/// (agent, short name, file under home)
pub const SOURCES: [(&str, &str, &str); 3] = [
    ("Codex", "codex", ".codex/AGENTS.md"),
    ("Gemini CLI", "gemini", ".gemini/GEMINI.md"),
    ("Qwen Code", "qwen", ".qwen/QWEN.md"),
];
/// The stem of a memory file has at most 60 characters, and a part number can follow the name.
const NAME_CHARS: usize = 54;
const DESCRIPTION_CHARS: usize = 150;
/// Room in a body for the line that names the source.
const PART_CHARS: usize = BODY_MAX - 400;

/// One memory to save.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub name: String,
    pub description: String,
    pub body: String,
}

fn kebab(s: &str) -> String {
    let mut out = String::new();
    for c in s.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

/// The text without the block that `pond install` wrote: that block is pond's own text, not a note of the user.
fn without_pond_block(text: &str) -> String {
    let (start, end) = (crate::install::MD_START, crate::install::MD_END);
    match (text.find(start), text.find(end)) {
        (Some(s), Some(e)) if e >= s => format!("{}{}", &text[..s], &text[e + end.len()..]),
        _ => text.to_string(),
    }
}

/// The sections of a Markdown text: (heading, body). A section starts at a line with `#` or `##`. The text before
/// the first heading is a section with an empty heading. A section with no text is left out.
fn sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, Vec<&str>)> = vec![(String::new(), Vec::new())];
    let mut fenced = false;
    for line in text.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        let heading = (!fenced).then(|| line.strip_prefix("## ").or_else(|| line.strip_prefix("# "))).flatten();
        match heading {
            Some(h) => out.push((h.trim().to_string(), Vec::new())),
            None => out.last_mut().expect("one section").1.push(line),
        }
    }
    out.into_iter().map(|(h, lines)| (h, lines.join("\n").trim().to_string())).filter(|(_, body)| !body.is_empty()).collect()
}

/// A long text in parts of at most `most` characters, cut between paragraphs where it can.
fn parts(body: &str, most: usize) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut cur = String::new();
    for para in body.split("\n\n") {
        let mut para: String = para.to_string();
        while para.chars().count() > most {
            let head: String = para.chars().take(most).collect();
            para = para.chars().skip(most).collect();
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
            out.push(head);
        }
        if cur.chars().count() + 2 + para.chars().count() > most && !cur.is_empty() {
            out.push(std::mem::take(&mut cur));
        }
        if !cur.is_empty() {
            cur.push_str("\n\n");
        }
        cur.push_str(&para);
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

/// The memories of one instruction file. `day` is the date of the import (YYYY-MM-DD).
pub fn notes(agent: &str, slug: &str, file: &str, text: &str, day: &str) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    for (heading, body) in sections(&without_pond_block(text)) {
        let title = if heading.is_empty() { "notes".to_string() } else { heading };
        let base: String = format!("{slug}-{}", kebab(&title)).chars().take(NAME_CHARS).collect();
        let base = base.trim_end_matches('-').to_string();
        let pieces = parts(&body, PART_CHARS);
        for (i, piece) in pieces.iter().enumerate() {
            let mut name = if pieces.len() > 1 { format!("{base}-p{}", i + 1) } else { base.clone() };
            // Two sections with the same heading must not take the same file name.
            let mut n = 2;
            while out.iter().any(|o| o.name == name) {
                name = format!("{base}-{n}");
                n += 1;
            }
            let description: String = format!("Imported from ~/{file} ({agent}): {title}").chars().take(DESCRIPTION_CHARS).collect();
            let body = format!("Imported on {day} from ~/{file} ({agent}), section \"{title}\". pond does not change that file.\n\n{piece}");
            out.push(Note { name, description: description.replace(['\n', '\r'], " "), body });
        }
    }
    out
}

/// What a run did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    pub saved: usize,
    pub existing: usize,
    pub failed: usize,
}

/// Read each source file under `home` and give each note to `remember` (the `remember` tool of the daemon). An
/// answer that starts with `exists:` says that an earlier run saved the note. `dry`: only print the names.
pub fn run(home: &Path, remember: &dyn Fn(Value) -> Result<String, String>, dry: bool, day: &str) -> Counts {
    let mut c = Counts::default();
    for (agent, slug, file) in SOURCES {
        let Ok(text) = std::fs::read_to_string(home.join(file)) else {
            println!("  {agent}: no ~/{file}");
            continue;
        };
        c.files += 1;
        let found = notes(agent, slug, file, &text, day);
        if found.is_empty() {
            println!("  {agent}: ~/{file} has no notes");
        }
        for n in found {
            if dry {
                println!("  {agent}: would save {} ({} characters)", n.name, n.body.chars().count());
                continue;
            }
            let args = json!({"name": n.name, "description": n.description, "type": "user", "scope": "global", "force_new": true, "body": n.body});
            match remember(args) {
                Ok(_) => {
                    c.saved += 1;
                    println!("  {agent}: saved {}", n.name);
                }
                Err(e) if e.starts_with("exists:") => c.existing += 1,
                Err(e) => {
                    c.failed += 1;
                    eprintln!("  {agent}: {} was not saved: {e}", n.name);
                }
            }
        }
    }
    c
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::collections::HashSet;

    const GEMINI: &str = "Prefer tabs in Go files.\n\n## Gemini Added Memories\n- The staging cluster is named heron.\n- Run the linter before a commit.\n\n\
                          ## Empty\n\n## Gemini Added Memories\n- A second list.\n\n```\n## not a heading\n```\n";

    #[test]
    fn each_section_is_one_memory_marked_with_its_source() {
        let got = notes("Gemini CLI", "gemini", ".gemini/GEMINI.md", GEMINI, "2026-12-15");
        let names: Vec<&str> = got.iter().map(|n| n.name.as_str()).collect();
        assert_eq!(names, ["gemini-notes", "gemini-gemini-added-memories", "gemini-gemini-added-memories-2"], "no memory for a section with no text");
        assert_eq!(got[1].description, "Imported from ~/.gemini/GEMINI.md (Gemini CLI): Gemini Added Memories");
        assert_eq!(got[1].body, "Imported on 2026-12-15 from ~/.gemini/GEMINI.md (Gemini CLI), section \"Gemini Added Memories\". pond does not change \
                                 that file.\n\n- The staging cluster is named heron.\n- Run the linter before a commit.");
        assert!(got[2].body.ends_with("```\n## not a heading\n```"), "a heading in a code block starts no section");
        assert!(got.iter().all(|n| crate::remember::stem_of(&n.name).as_deref() == Ok(n.name.as_str())), "each name is a file stem as it is");
    }

    #[test]
    fn the_block_of_pond_is_no_note_and_a_long_section_has_parts() {
        let block = format!("{}\n## Memory and decisions (pond)\n- Call decisions.\n{}\n", crate::install::MD_START, crate::install::MD_END);
        assert!(notes("Codex", "codex", ".codex/AGENTS.md", &block, "2026-12-15").is_empty());
        let with_user = format!("# Rules\nBe brief.\n\n{block}");
        let got = notes("Codex", "codex", ".codex/AGENTS.md", &with_user, "2026-12-15");
        assert_eq!((got.len(), got[0].name.as_str()), (1, "codex-rules"));
        assert!(!got[0].body.contains("pond)"), "{}", got[0].body);
        let long = format!("## Long\n{}", vec!["a paragraph of words. ".repeat(100); 12].join("\n\n"));
        let got = notes("Qwen Code", "qwen", ".qwen/QWEN.md", &long, "2026-12-15");
        assert_eq!(got.iter().map(|n| n.name.as_str()).collect::<Vec<_>>(), ["qwen-long-p1", "qwen-long-p2", "qwen-long-p3"]);
        assert!(got.iter().all(|n| n.body.chars().count() <= BODY_MAX));
        let heading = format!("## {}\ntext", "word ".repeat(40));
        assert!(notes("Qwen Code", "qwen", ".qwen/QWEN.md", &heading, "2026-12-15")[0].name.len() <= NAME_CHARS);
    }

    #[test]
    fn a_second_run_saves_nothing_again_and_the_source_files_stay_as_they_are() {
        let home = std::env::temp_dir().join(format!("pond-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(home.join(".gemini")).unwrap();
        std::fs::create_dir_all(home.join(".codex")).unwrap();
        std::fs::write(home.join(".gemini/GEMINI.md"), GEMINI).unwrap();
        std::fs::write(home.join(".codex/AGENTS.md"), "Use British spelling.\n").unwrap();
        let saved: RefCell<HashSet<String>> = RefCell::new(HashSet::new());
        let remember = |a: Value| {
            let name = a["name"].as_str().unwrap().to_string();
            assert_eq!((&a["type"], &a["scope"], &a["force_new"]), (&json!("user"), &json!("global"), &json!(true)));
            if saved.borrow_mut().insert(name.clone()) { Ok(String::new()) } else { Err(format!("exists: claude:memory/-h/{name}; pass id to update")) }
        };
        assert_eq!(run(&home, &remember, true, "2026-12-15"), Counts { files: 2, ..Default::default() }, "a dry run saves nothing");
        assert_eq!(run(&home, &remember, false, "2026-12-15"), Counts { files: 2, saved: 4, existing: 0, failed: 0 });
        assert_eq!(run(&home, &remember, false, "2026-12-16"), Counts { files: 2, saved: 0, existing: 4, failed: 0 });
        assert_eq!(saved.borrow().len(), 4);
        assert_eq!(std::fs::read_to_string(home.join(".gemini/GEMINI.md")).unwrap(), GEMINI);
        assert_eq!(std::fs::read_to_string(home.join(".codex/AGENTS.md")).unwrap(), "Use British spelling.\n");
        let refuse = |_: Value| Err("pond is not running on port 1".to_string());
        assert_eq!(run(&home, &refuse, false, "2026-12-15").failed, 4);
        std::fs::remove_dir_all(&home).unwrap();
    }
}
