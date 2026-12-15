use super::*;
use crate::bus::Reader;
use crate::bus::sim::Sim;

const NOW: i64 = 1_800_000_000;

struct Fixture {
    s: Sim,
    bus: store::Db,
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let s = Sim::new(&format!("events-{name}"));
        let bus = crate::bus::open(&s.dir.join("bus.db")).unwrap();
        Fixture { s, bus }
    }

    fn run_as(&self, mode: HookMode, body: Value, at: i64) -> Option<String> {
        let env = Env { bus: &self.bus, binds: Some(&self.s.binds), home: &self.s.home, mode };
        let answer = handle("pre-edit", body.to_string().as_bytes(), &env, Instant::now(), at)?;
        let out = &answer["hookSpecificOutput"];
        assert_eq!(out["hookEventName"], "PreToolUse");
        assert_eq!(answer.as_object().unwrap().len(), 1, "no decision and no other field: {answer}");
        assert_eq!(out.as_object().unwrap().len(), 2, "no permission decision: the edit is never blocked: {answer}");
        Some(out["additionalContext"].as_str().unwrap().to_string())
    }

    fn body(&self, session: &str, cwd: &Path, file: &str) -> Value {
        json!({"session_id": session, "cwd": cwd, "file": cwd.join(file), "transcript_path": self.s.transcript(session)})
    }

    /// The hook before an edit of `file` by a session in the main checkout.
    fn run(&self, session: &str, file: &str, at: i64) -> Option<String> {
        self.run_as(HookMode::Shadow, self.body(session, &self.s.app, file), at)
    }

    fn card(&self, session: &str, at: i64) -> Option<String> {
        let r = Reader { session: Some(session.into()), ..Default::default() };
        crate::bus::card(&self.bus, &r, &self.s.repo(), at).map(|c| c.text)
    }

    fn count(&self, db: &store::Db, table: &str) -> i64 {
        db.read(|c| c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))).unwrap()
    }
}

#[test]
fn an_edit_of_a_file_that_another_session_changed_gets_one_warning_in_10_minutes() {
    let f = Fixture::new("warn");
    f.s.prompt("sess-a-1", "In client.py, make fetch() retry when a request fails.", NOW);
    assert_eq!(f.run("sess-a-1", "src/client.py", NOW + 5), None, "no other session yet");
    f.s.edit("sess-a-1", "src/client.py", NOW + 6);
    f.s.prompt("sess-b-1", "In client.py, add a request timeout setting to fetch().", NOW + 20);
    let text = f.run("sess-b-1", "src/client.py", NOW + 70).expect("a warning");
    assert!(text.starts_with("pond: this edit is on src/client.py. Another agent session of this user changed this file a short time ago:\n\
                              - claude-code sess-a-1@main changed it 1 min ago. It works on: In client.py, make fetch() retry when a request fails.\n\
                              Read the file again now"), "{text}");
    assert!(text.contains("post a question with the post tool (files: src/client.py)") && text.contains("pond did not block the edit"), "{text}");
    assert!(text.contains(presence::ROSTER_HEADER), "the first answer of a session also has the roster: {text}");
    // the same file again, and a file that no other session changed
    assert_eq!(f.run("sess-b-1", "src/client.py", NOW + 80), None);
    assert_eq!(f.run("sess-b-1", "README.md", NOW + 80), None);
    // 10 minutes after the warning it comes again, while the other session is active and its change is new enough
    let again = f.run("sess-b-1", "src/client.py", NOW + 70 + presence::WARN_SECS + 1).expect("a second warning");
    assert!(again.starts_with("pond: this edit is on src/client.py.") && !again.contains(presence::ROSTER_HEADER), "{again}");
    // a subagent of another session gets the warning, and no roster
    let mut sub = f.body("sess-c-1", &f.s.app, "src/client.py");
    sub["agent_id"] = json!("agent-1");
    let text = f.run_as(HookMode::On, sub, NOW + 90).expect("a warning for the subagent");
    assert!(text.contains("sess-a-1@main changed it") && !text.contains(presence::ROSTER_HEADER), "{text}");
    // the session that changed the file gets no warning about itself; the other sessions are new for it
    let own = f.run("sess-a-1", "src/client.py", NOW + 106).expect("the roster");
    assert!(own.starts_with(presence::ROSTER_HEADER) && !own.contains("this edit is on") && !own.contains("sess-a-1"), "{own}");
    // an edit that failed is no change of the file
    f.s.edit_as("sess-b-1", "Edit", "docs/guide.md", true, NOW + 110);
    assert_eq!(f.run("sess-a-1", "docs/guide.md", NOW + 120), None);
    // 30 minutes after the change: no warning
    f.s.prompt("sess-a-1", "go on with the next step of the plan please", NOW + presence::TOUCH_SECS);
    let late = f.run("sess-d-1", "src/client.py", NOW + presence::TOUCH_SECS + 10);
    assert!(late.is_some_and(|t| t.contains("sess-a-1@main") && !t.contains("this edit is on")));
}

#[test]
fn the_mode_off_stores_and_adds_nothing() {
    let f = Fixture::new("off");
    f.s.prompt("off-a", "In client.py, make fetch() retry when a request fails.", NOW);
    f.s.edit("off-a", "a.py", NOW + 1);
    assert_eq!(f.run_as(HookMode::Off, f.body("off-b", &f.s.app, "a.py"), NOW + 2), None);
    assert_eq!((f.count(&f.s.binds, "session_bind"), f.count(&f.bus, "seen")), (1, 0));
    assert!(f.run_as(HookMode::On, f.body("off-b", &f.s.app, "a.py"), NOW + 3).is_some());
    assert_eq!((f.count(&f.s.binds, "session_bind"), f.count(&f.bus, "seen")), (2, 2), "the warning and the roster");
}

#[test]
fn the_event_binds_a_session_whose_prompts_were_too_short_for_the_prompt_hook() {
    let f = Fixture::new("bind");
    f.s.prompt("bind-b", "Add a request timeout setting to fetch().", NOW);
    assert_eq!(f.run("bind-a", "src/client.py", NOW + 10).map(|t| t.starts_with(presence::ROSTER_HEADER)), Some(true));
    let text = f.run("bind-b", "README.md", NOW + 20).expect("the roster");
    assert_eq!(text, format!("{}\n- claude-code bind-a@main, active less than 1 min ago", presence::ROSTER_HEADER));
    // The transcript of bind-a does not have the edit yet: the event itself is the evidence for some seconds.
    let soon = f.run("bind-b", "src/client.py", NOW + 21).expect("a warning");
    assert!(soon.starts_with("pond: this edit is on src/client.py.") && soon.contains("- claude-code bind-a@main changed it less than 1 min ago."), "{soon}");
    assert_eq!(f.run("bind-c", "src/client.py", NOW + 40).map(|t| t.contains("this edit is on")), Some(false), "the transcript is the source after that");
    let file: Option<String> = f.s.binds.read(|c| c.query_row("SELECT transcript_path FROM session_bind WHERE session_id = 'bind-a'", [], |r| r.get(0))).unwrap();
    assert_eq!(file.as_deref(), Some(&*f.s.transcript("bind-a").to_string_lossy()));
}

#[test]
fn the_pre_edit_answer_delivers_the_messages_that_the_session_did_not_receive() {
    let f = Fixture::new("mail");
    let from = Reader { session: Some("mail-a".into()), ..Default::default() };
    crate::bus::post(&f.bus, &crate::bus::Post {
        from: &from, repo: &f.s.repo(), client: "claude-code", kind: "decision", text: "fetch() makes 4 attempts with a delay that doubles",
        files: vec!["src/client.py".into()], branch: Some("main".into()), reply_to: None,
    }, NOW).unwrap();
    let text = f.run("mail-b", "docs/notes.md", NOW + 30).expect("the card");
    assert!(text.starts_with("Messages from other agents"), "{text}");
    assert!(text.contains("claude-code mail-a@main decision [m1]: fetch() makes 4 attempts with a delay that doubles (files: src/client.py)"), "{text}");
    assert_eq!(f.run("mail-b", "docs/notes.md", NOW + 31), None, "a message comes one time");
    assert_eq!(f.card("mail-b", NOW + 32), None, "the prompt hook does not send it again");
    assert_eq!(f.run("mail-a", "docs/a.md", NOW + 33).map(|t| t.contains("Messages from")), Some(false), "the sender gets the roster only");
    // a subagent does not take the messages of its session
    let mut sub = f.body("mail-c", &f.s.app, "docs/c.md");
    sub["agent_id"] = json!("agent-1");
    assert_eq!(f.run_as(HookMode::On, sub, NOW + 34), None);
    assert!(f.card("mail-c", NOW + 35).is_some());
    // an answer that comes after the deadline of the client stores no mark
    let mut late = f.body("mail-d", &f.s.app, "docs/d.md");
    late["deadline_ms"] = json!(crate::hook::SEND_MARGIN_MS);
    assert_eq!(f.run_as(HookMode::On, late, NOW + 36), None);
    assert!(f.card("mail-d", NOW + 37).is_some());
}

#[test]
fn the_answer_has_the_result_of_a_turn_of_another_session_one_time() {
    let f = Fixture::new("result");
    f.s.prompt("res-a", "In client.py, make fetch() retry when a request fails.", NOW);
    f.s.edit("res-a", "src/client.py", NOW + 5);
    f.s.say("res-a", &format!("Done. `fetch()` in {}/src/client.py makes **4 attempts**.", f.s.app.display()), true, NOW + 9);
    let text = f.run("res-b", "docs/notes.md", NOW + 30).expect("the result and the roster");
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], presence::RESULTS_HEADER);
    assert_eq!(lines[1], "- 08:00Z (now) claude-code res-a@main: Done. `fetch()` in src/client.py makes **4 attempts**. (files: src/client.py)");
    assert_eq!((lines[2], lines[3]), ("", presence::ROSTER_HEADER));
    assert_eq!(f.run("res-b", "docs/notes.md", NOW + 31), None);
    assert_eq!(f.run("res-a", "docs/a.md", NOW + 32).map(|t| t.contains("Turn results")), Some(false), "never its own result");
}

#[test]
fn the_fields_of_a_large_input_come_from_its_text() {
    let small = json!({"session_id": "s-1", "cwd": "/w/app", "hook_event_name": "PreToolUse", "tool_name": "NotebookEdit",
                       "tool_input": {"notebook_path": "/w/app/n.ipynb", "new_source": "x"}});
    let f = fields(small.to_string().as_bytes()).unwrap();
    assert_eq!((f["session_id"].as_str(), f["file"].as_str()), (Some("s-1"), Some("/w/app/n.ipynb")));
    // The content of the file holds text that looks like a field, and the input is cut before its end.
    let content = format!("{{\"file_path\": \"/wrong\", \"session_id\": \"wrong\"}} {}", "x".repeat(PARSE_MAX));
    let large = json!({"session_id": "s-2", "transcript_path": "/t.jsonl", "cwd": "/w/a \"b\"", "hook_event_name": "PreToolUse", "tool_name": "Write",
                       "tool_input": {"file_path": "/w/app/src/é \\ big.py", "content": content}}).to_string();
    let cut = &large.as_bytes()[..large.len() - 100];
    assert!(serde_json::from_slice::<Value>(cut).is_err());
    let f = fields(cut).unwrap();
    assert_eq!((f["session_id"].as_str(), f["cwd"].as_str(), f["file"].as_str()), (Some("s-2"), Some("/w/a \"b\""), Some("/w/app/src/é \\ big.py")));
    assert_eq!((f["tool_name"].as_str(), f["agent_id"].as_str(), f["transcript_path"].as_str()), (Some("Write"), None, Some("/t.jsonl")));
    assert_eq!(scan("{\"a\": 1, \"b\": \"x\"}", "a"), None);
    assert_eq!(scan("{\"t\": \"say \\\"b\\\": \\\"no\\\"\", \"b\": \"yes\"}", "b").as_deref(), Some("yes"));
}

#[test]
fn two_worktrees_of_one_repo_share_the_channel_and_the_warning_names_the_other_copy() {
    let f = Fixture::new("worktree");
    let second = f.s.worktree("app-timeout", "timeout");
    assert_eq!(crate::bus::repo_of(&second.to_string_lossy(), &f.s.home), Some(f.s.repo()));
    let in_second = |session: &str, file: &str, at: i64| f.run_as(HookMode::Shadow, f.body(session, &second, file), at);
    f.s.prompt("tree-a-1", "In client.py, make fetch() retry when a request fails.", NOW);
    f.s.edit("tree-a-1", "src/client.py", NOW + 10);
    f.s.say("tree-a-1", &format!("{}/src/client.py: fetch() makes 4 attempts.", f.s.app.display()), true, NOW + 20);
    let text = in_second("tree-b-1", "src/client.py", NOW + 70).expect("a warning");
    assert!(text.starts_with("pond: this edit is on src/client.py. Another agent session of this user changed this file a short time ago:\n\
                              - claude-code tree-a-1@main changed its own copy in another worktree (branch main) 1 min ago. \
                              It works on: In client.py, make fetch() retry when a request fails.\n\
                              The change in the other worktree is not in your copy of the file: the two branches meet at a merge."), "{text}");
    assert!(!text.contains("Read the file again now") && text.contains("The decisions tool with the subject of your change"), "{text}");
    assert!(text.contains("claude-code tree-a-1@main: src/client.py: fetch() makes 4 attempts. (files: src/client.py)"),
            "the result has no path of the other worktree: {text}");
    assert!(text.contains("- claude-code tree-a-1@main, in another worktree, active 1 min ago, works on: In client.py"), "{text}");
    f.s.bind_in("tree-b-1", &second, NOW + 75);
    f.s.edit("tree-b-1", "src/client.py", NOW + 80);
    let back = f.run("tree-a-1", "src/client.py", NOW + 90).expect("a warning");
    assert!(back.contains("- claude-code tree-b-1@timeout changed its own copy in another worktree (branch timeout) less than 1 min ago."), "{back}");
    let third = f.run("tree-c-1", "src/client.py", NOW + 95).expect("a warning for a third session in the first worktree");
    assert!(third.contains("tree-a-1@main changed it 1 min ago") && third.contains("(branch timeout)"), "{third}");
    assert!(third.contains("Read the file again now") && third.contains("The change in the other worktree is not in your copy"), "{third}");
}

#[test]
fn a_session_in_a_folder_that_is_in_no_repo_stores_and_gets_nothing() {
    let f = Fixture::new("no-repo");
    let plain = f.s.home.join("notes");
    std::fs::create_dir_all(&plain).unwrap();
    for session in ["plain-a", "plain-b"] {
        assert_eq!(f.run_as(HookMode::Shadow, f.body(session, &plain, "plan.md"), NOW), None, "no warning and no roster");
    }
    assert_eq!((f.count(&f.s.binds, "session_bind"), f.count(&f.bus, "seen")), (0, 0));
}
