//! The user's own agent skills: the folders with a `SKILL.md` file directly in `~/.claude/skills` and
//! `~/.agents/skills`. Skills that a plugin installed are not the user's own, and they are not read.
//!
//! A skill is its folder: `SKILL.md` and the text files beside it. pond reads them and changes nothing.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde::Serialize;

/// The folders of skills, below the home folder.
pub const ROOTS: [&str; 2] = [".claude/skills", ".agents/skills"];
/// The maximum number of files of one skill.
pub const FILES_MAX: usize = 64;
/// The maximum size of one file. A larger file is not a prompt or a small script.
pub const FILE_BYTES_MAX: u64 = 256 * 1024;

/// One text file of a skill. `path` is relative to the folder of the skill.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct File {
    pub path: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Skill {
    /// The name of the folder.
    pub id: String,
    /// `name` of the front matter, else the name of the folder.
    pub name: String,
    pub description: String,
    /// The folder, with links resolved.
    pub path: String,
    /// The newest change time of its files (RFC 3339, UTC).
    pub updated_at: Option<String>,
    /// `SKILL.md` first, then the other files by path.
    pub files: Vec<File>,
    /// The number of files left out: not text, too large, or above the maximum number.
    pub skipped: usize,
}

/// The value of `key` in the front matter of a SKILL.md text. Only a value on one line is read.
pub fn front(text: &str, key: &str) -> Option<String> {
    let mut lines = text.lines();
    if lines.next()?.trim() != "---" {
        return None;
    }
    for l in lines.take_while(|l| l.trim() != "---") {
        if let Some(v) = l.strip_prefix(key).and_then(|r| r.strip_prefix(':')) {
            let v = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            return (!v.is_empty()).then(|| v.to_string());
        }
    }
    None
}

/// The files of `dir`, with paths relative to `root`. A link is not followed, so that a skill cannot pull in
/// files from outside its folder.
fn walk(root: &Path, dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for p in paths {
        let hidden = p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.'));
        let Ok(m) = std::fs::symlink_metadata(&p) else { continue };
        if hidden || m.file_type().is_symlink() {
            continue;
        }
        if m.is_dir() {
            walk(root, &p, out);
        } else if let Ok(rel) = p.strip_prefix(root) {
            out.push(rel.to_path_buf());
        }
    }
}

fn read(id: &str, dir: &Path) -> Option<Skill> {
    let main = std::fs::read_to_string(dir.join("SKILL.md")).ok()?;
    let mut rels = Vec::new();
    walk(dir, dir, &mut rels);
    let mut files = vec![File { path: "SKILL.md".into(), text: main.clone() }];
    let (mut skipped, mut newest) = (0, None::<std::time::SystemTime>);
    for rel in rels {
        let p = dir.join(&rel);
        let Ok(m) = std::fs::metadata(&p) else { continue };
        if let Ok(t) = m.modified() {
            newest = Some(newest.map_or(t, |n| n.max(t)));
        }
        if rel == Path::new("SKILL.md") {
            continue;
        }
        match std::fs::read_to_string(&p) {
            Ok(text) if m.len() <= FILE_BYTES_MAX && files.len() < FILES_MAX => files.push(File { path: rel.to_string_lossy().into_owned(), text }),
            _ => skipped += 1,
        }
    }
    Some(Skill {
        id: id.to_string(),
        name: front(&main, "name").unwrap_or_else(|| id.to_string()),
        description: front(&main, "description").unwrap_or_default(),
        path: dir.to_string_lossy().into_owned(),
        updated_at: newest.map(|t| chrono::DateTime::<chrono::Utc>::from(t).to_rfc3339_opts(chrono::SecondsFormat::Millis, true)),
        files,
        skipped,
    })
}

/// The user's own skills below `home`, by id. A skill that both roots name (one is a link to the other) comes
/// one time.
pub fn list(home: &Path) -> Vec<Skill> {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut out: Vec<Skill> = Vec::new();
    for root in ROOTS {
        let Ok(entries) = std::fs::read_dir(home.join(root)) else { continue };
        for e in entries.flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            // the folder itself can be a link: the user's skills are often links into another folder
            let Ok(dir) = std::fs::canonicalize(e.path()) else { continue };
            if id.starts_with('.') || !dir.join("SKILL.md").is_file() || !seen.insert(dir.clone()) {
                continue;
            }
            if out.iter().any(|s| s.id == id) {
                continue;
            }
            out.extend(read(&id, &dir));
        }
    }
    out.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// The number of the user's own skills below `home`.
pub fn count(home: &Path) -> usize {
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut ids: HashSet<String> = HashSet::new();
    for root in ROOTS {
        for e in std::fs::read_dir(home.join(root)).into_iter().flatten().flatten() {
            let id = e.file_name().to_string_lossy().into_owned();
            let Ok(dir) = std::fs::canonicalize(e.path()) else { continue };
            if !id.starts_with('.') && dir.join("SKILL.md").is_file() && seen.insert(dir) {
                ids.insert(id);
            }
        }
    }
    ids.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pond-skills-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::canonicalize(&d).unwrap()
    }

    fn put(p: &Path, text: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }

    #[test]
    fn the_front_matter_gives_one_line_values() {
        let text = "---\nname: \"spot-check\"\ndescription: Check a record. Use when: asked\n---\nname: body\n";
        assert_eq!(front(text, "name").as_deref(), Some("spot-check"));
        assert_eq!(front(text, "description").as_deref(), Some("Check a record. Use when: asked"));
        assert_eq!(front(text, "license"), None);
        assert_eq!(front("name: x\n", "name"), None, "no front matter");
    }

    #[test]
    fn a_list_has_the_users_own_skills_one_time_each() {
        let home = scratch("list");
        let agents = home.join(".agents/skills");
        let claude = home.join(".claude/skills");
        put(&agents.join("search/SKILL.md"), b"---\nname: search\ndescription: Find code.\n---\nUse the tool.\n");
        put(&agents.join("search/scripts/run.sh"), b"#!/bin/sh\n");
        put(&agents.join("search/logo.png"), &[0xff, 0xfe, 0x00, 0x80]);
        put(&agents.join("search/.cache/x"), b"hidden");
        put(&claude.join("local/SKILL.md"), b"no front matter\n");
        put(&claude.join("synced/abc/plugin-skill/SKILL.md"), b"---\nname: theirs\n---\n");
        put(&claude.join(".trash/old/SKILL.md"), b"old\n");
        put(&home.join("outside.txt"), b"not of the skill");
        std::os::unix::fs::symlink(agents.join("search"), claude.join("search")).unwrap();
        std::os::unix::fs::symlink(home.join("outside.txt"), claude.join("local/link.txt")).unwrap();

        let got = list(&home);
        assert_eq!(got.iter().map(|s| s.id.as_str()).collect::<Vec<_>>(), ["local", "search"], "no plugin skill, no hidden folder");
        assert_eq!(count(&home), 2);
        let (local, search) = (&got[0], &got[1]);
        assert_eq!((local.name.as_str(), local.description.as_str()), ("local", ""));
        assert_eq!(local.files.len(), 1, "a link in the folder is not followed");
        assert_eq!((search.name.as_str(), search.description.as_str()), ("search", "Find code."));
        assert_eq!(search.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["SKILL.md", "scripts/run.sh"]);
        assert_eq!(search.skipped, 1, "the file that is not text");
        assert_eq!(search.path, agents.join("search").to_string_lossy());
        assert!(search.updated_at.is_some());
        std::fs::remove_dir_all(&home).unwrap();
    }
}
