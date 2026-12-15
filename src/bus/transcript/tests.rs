use std::io::Write;
use std::sync::Arc;

use super::*;
use crate::bus::sim::Sim;

const NOW: i64 = 1_800_000_000;

#[test]
fn a_transcript_gives_the_task_the_changed_files_and_the_result_of_each_turn_that_changed_files() {
    let s = Sim::new("transcript");
    let file = s.transcript("t-a");
    assert_eq!(activity(&file), None, "no file yet");
    s.prompt("t-a", "yes", NOW);
    s.prompt("t-a", "/compact keep the decisions", NOW + 1);
    s.prompt("t-a", "In client.py, make  fetch() retry\nwhen a request fails.", NOW + 2);
    s.say("t-a", "I will read the file first.", false, NOW + 3);
    s.edit("t-a", "src/client.py", NOW + 4);
    s.edit_as("t-a", "Write", "README.md", false, NOW + 5);
    s.edit_as("t-a", "Edit", "refused.py", true, NOW + 6);
    s.edit_as("t-a", "NotebookEdit", "notes.ipynb", false, NOW + 7);
    let a = activity(&file).unwrap();
    assert_eq!(a.work.as_deref(), Some("In client.py, make fetch() retry when a request fails."));
    assert_eq!(a.last, a.work);
    let app = s.repo();
    let edits: Vec<(&str, Option<&str>, i64)> = a.edits.iter().map(|e| (e.file.as_str(), e.repo.as_deref(), e.at)).collect();
    assert_eq!(edits, vec![("src/client.py", Some(app.as_str()), NOW + 4), ("README.md", Some(app.as_str()), NOW + 5),
                           ("notes.ipynb", Some(app.as_str()), NOW + 7)], "an edit that failed changed no file");
    assert!(a.results.is_empty(), "the turn has no end yet: its last text can be a step and not the result");
    let long = format!("Done.\n\n`fetch()` in {}/src/client.py now makes **4 attempts**. {}", s.app.display(), "More detail. ".repeat(60));
    s.say("t-a", &long, true, NOW + 8);
    let a = activity(&file).unwrap();
    assert_eq!(a.results.len(), 1);
    let r = &a.results[0];
    assert!(r.text.starts_with("Done. `fetch()` in src/client.py now makes **4 attempts**. More detail.") && r.text.ends_with('…'), "{}", r.text);
    assert_eq!((r.text.chars().count(), r.at), (crate::bus::TEXT_CHARS, NOW + 8));
    let names: Vec<&str> = r.files.iter().map(|f| f.rsplit('/').next().unwrap()).collect();
    assert_eq!(names, vec!["client.py", "README.md", "notes.ipynb"]);
    // a turn with no edit has no result; a turn with no end mark ends at the next prompt
    s.prompt("t-a", "What does fetch() do now, in one sentence?", NOW + 20);
    s.say("t-a", "It retries.", true, NOW + 21);
    s.prompt("t-a", "Now make upload() in uploader.py retry in the same way.", NOW + 30);
    s.edit("t-a", "src/client.py", NOW + 31);
    s.edit("t-a", "uploader.py", NOW + 32);
    s.say("t-a", "upload() uses the policy of fetch().", false, NOW + 33);
    s.prompt("t-a", "thanks", NOW + 40);
    let a = activity(&file).unwrap();
    assert_eq!((a.work.as_deref(), a.last.as_deref()),
               (Some("In client.py, make fetch() retry when a request fails."), Some("Now make upload() in uploader.py retry in the same way.")));
    assert_eq!(a.results.len(), 2);
    assert_eq!((a.results[1].text.as_str(), a.results[1].at, a.results[1].files.len()), ("upload() uses the policy of fetch().", NOW + 33, 2));
    let last: Vec<(&str, i64)> = a.edits.iter().map(|e| (e.file.as_str(), e.at)).collect();
    assert_eq!(last, vec![("README.md", NOW + 5), ("notes.ipynb", NOW + 7), ("src/client.py", NOW + 31), ("uploader.py", NOW + 32)],
               "one row for each file, with its newest change");
    // a file outside each repo keeps its full path
    let loose = s.home.join("notes/todo.md").to_string_lossy().into_owned();
    assert_eq!(place(&loose, &s.app.to_string_lossy()), (None, loose.clone()));
    assert_eq!(place("src/a.rs", &s.app.to_string_lossy()), (Some(app), "src/a.rs".into()));
}

#[test]
fn a_subagent_a_skill_text_and_a_tool_result_are_no_prompt() {
    let s = Sim::new("transcript-skip");
    let file = s.transcript("t-b");
    s.prompt("t-b", "Change the settings table in the README of this repo.", NOW);
    let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
    for line in [
        serde_json::json!({"type": "user", "isSidechain": true, "message": {"content": "A task for a subagent with enough words in it."}}),
        serde_json::json!({"type": "user", "isMeta": true, "message": {"content": [{"type": "text", "text": "The text of a skill with enough words in it."}]}}),
        serde_json::json!({"type": "assistant", "isSidechain": true, "message": {"content": [
            {"type": "tool_use", "id": "x1", "name": "Edit", "input": {"file_path": "/w/sub.py"}}]}}),
        serde_json::json!({"type": "attachment", "attachment": {"text": "\"type\":\"user\" and \"type\":\"assistant\" inside a text"}}),
    ] {
        writeln!(f, "{line}").unwrap();
    }
    writeln!(f, "not json at all with \"type\":\"user\" in it").unwrap();
    let a = activity(&file).unwrap();
    assert_eq!((a.work.as_deref(), a.last.as_deref(), a.edits.len()),
               (Some("Change the settings table in the README of this repo."), Some("Change the settings table in the README of this repo."), 0));
}

#[test]
fn an_unchanged_file_is_not_read_again_and_a_longer_file_is_read_from_the_last_position() {
    let s = Sim::new("transcript-cache");
    let file = s.transcript("t-c");
    s.prompt("t-c", "In client.py, make fetch() retry when a request fails.", NOW);
    // More than the first read takes: the task comes from the start of the file, and the old edit is not seen.
    s.edit("t-c", "old.py", NOW + 1);
    for _ in 0..40 {
        s.filler("t-c", 40_000);
    }
    s.edit("t-c", "src/client.py", NOW + 2);
    assert!(std::fs::metadata(&file).unwrap().len() > FIRST_BYTES);
    let first = activity(&file).unwrap();
    assert_eq!(first.work.as_deref(), Some("In client.py, make fetch() retry when a request fails."));
    assert_eq!(first.edits.iter().map(|e| e.file.as_str()).collect::<Vec<_>>(), vec!["src/client.py"]);
    let again = activity(&file).unwrap();
    assert!(Arc::ptr_eq(&first, &again), "the same size and time: the parsed result of before");
    // a line that Claude Code did not finish yet is read with the next call
    let half = serde_json::json!({"type": "assistant", "timestamp": "2027-01-15T08:00:09.000Z", "cwd": s.app, "message": {"stop_reason": "end_turn",
        "content": [{"type": "text", "text": "fetch() makes 4 attempts."}]}}).to_string();
    let mut f = std::fs::OpenOptions::new().append(true).open(&file).unwrap();
    f.write_all(&half.as_bytes()[..40]).unwrap();
    f.flush().unwrap();
    assert!(activity(&file).unwrap().results.is_empty());
    f.write_all(&half.as_bytes()[40..]).unwrap();
    f.write_all(b"\n").unwrap();
    f.flush().unwrap();
    let grown = activity(&file).unwrap();
    assert_eq!(grown.results.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["fetch() makes 4 attempts."]);
    assert_eq!(grown.edits.len(), 1, "the edits of before the new bytes stay");
    // a file that is new under the same name
    std::fs::write(&file, "").unwrap();
    s.prompt("t-c", "Write the release notes for version 2 of the client.", NOW + 60);
    let new = activity(&file).unwrap();
    assert_eq!((new.work.as_deref(), new.edits.len(), new.results.len()), (Some("Write the release notes for version 2 of the client."), 0, 0));
}
