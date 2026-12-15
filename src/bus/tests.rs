use serde_json::json;

use super::presence::Here;
use super::sim::Sim;
use super::*;

const APP: &str = "github.com/me/app";
const WEB: &str = "github.com/me/web";
const NOW: i64 = 1_800_000_000;

fn bus() -> Db {
    Db::memory(SCHEMA).unwrap()
}

fn session(id: &str) -> Reader {
    Reader { session: Some(id.into()), ..Default::default() }
}

fn who(session_id: &str, repo: &str) -> Who {
    Who { reader: session(session_id), repo: Some(repo.into()), cwd: "/w/app".into(), client: "claude-code".into(), branch: Some("main".into()) }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

fn send(db: &Db, from: &Reader, repo: &str, text: &str, at: i64) -> Message {
    post(db, &Post { from, repo, client: "claude-code", kind: "note", text, files: Vec::new(), branch: None, reply_to: None }, at).unwrap()
}

fn new_for(db: &Db, r: &Reader, repo: &str) -> Vec<String> {
    messages_for(db, r, &Ask { repo, since: NOW - KEEP_SECS, received_too: false }).into_iter().map(|m| m.text).collect()
}

fn count_in(db: &Db, table: &str) -> i64 {
    db.read(|c| c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))).unwrap()
}

#[test]
fn a_message_goes_once_to_the_other_sessions_of_the_repo_and_never_to_its_sender() {
    let db = bus();
    let (a, b, c) = (who("s-a", APP), who("s-b", APP), who("s-c", WEB));
    let out = post_in(&db, &a, &args(json!({"kind": "decision", "text": "the  retry queue\nuses backoff", "files": ["src/retry.rs"]})), NOW).unwrap();
    assert!(out.starts_with("Posted m1 (decision) to app."), "{out}");
    let mine = inbox_in(&db, None, &a, &args(json!({})), NOW).unwrap();
    assert!(mine.starts_with("No new messages from other agents in app."), "{mine}");
    assert!(inbox_in(&db, None, &a, &args(json!({"all": true})), NOW).unwrap().starts_with("No messages"), "all=true does not give a sender its own");
    let first = inbox_in(&db, None, &b, &args(json!({})), NOW + 120).unwrap();
    assert!(first.contains("(2 min ago) claude-code s-a@main decision [m1]: the retry queue uses backoff (files: src/retry.rs)"), "{first}");
    let second = inbox_in(&db, None, &b, &args(json!({})), NOW + 130).unwrap();
    assert!(second.starts_with("No new messages"), "{second}");
    assert!(inbox_in(&db, None, &b, &args(json!({"all": true})), NOW + 130).unwrap().contains("[m1]"));
    let other = inbox_in(&db, None, &c, &args(json!({})), NOW + 130).unwrap();
    assert!(other.starts_with("No new messages from other agents in web."), "{other}");
    // a session of another repo reads this repo when it names it, by the name that the hook shows
    let named = inbox_in(&db, None, &c, &args(json!({"repo": "app"})), NOW + 130).unwrap();
    assert!(named.contains("[m1] in app: the retry queue") && !named.contains("No other session"), "{named}");
    assert!(inbox_in(&db, None, &c, &args(json!({"repo": "app"})), NOW + 131).unwrap().starts_with("No new messages from other agents in app."));
    assert!(new_for(&db, &c.reader, WEB).is_empty());
}

#[test]
fn the_card_has_the_5_newest_messages_of_the_last_24_hours() {
    let db = bus();
    let (a, b) = (session("s-a"), session("s-b"));
    send(&db, &a, APP, "two days old", NOW - 2 * 86400);
    send(&db, &a, APP, "too old by a minute", NOW - CARD_AGE_SECS - 60);
    for i in 1..=7 {
        send(&db, &a, APP, &format!("fresh {i}"), NOW - 3600 + i);
    }
    assert!(card(&db, &a, APP, NOW).is_none(), "the sender gets no card");
    let c = card(&db, &b, APP, NOW).unwrap();
    let lines: Vec<&str> = c.text.lines().collect();
    assert!(lines[0].starts_with("Messages from other agents"), "{}", c.text);
    let texts: Vec<&str> = lines[1..6].iter().map(|l| l.rsplit(": ").next().unwrap()).collect();
    assert_eq!(texts, vec!["fresh 3", "fresh 4", "fresh 5", "fresh 6", "fresh 7"], "newest last");
    assert_eq!(lines[6], "2 earlier messages are not shown. Call inbox with all=true to read them.");
    assert_eq!((c.shown, c.ids.len(), lines.len()), (5, 7, 7));
    assert!(lines[1].starts_with("- ") && lines[1].contains("(59 min ago) claude-code s-a note [m5]: fresh 3"), "{}", lines[1]);
    assert_eq!(mark(&db, &b, APP, &c.ids, NOW).unwrap(), 1);
    assert_eq!(mark(&db, &b, APP, &c.ids, NOW).unwrap(), 0, "a second request of the same prompt stores nothing new");
    assert!(card(&db, &b, APP, NOW).is_none(), "a card comes one time");
    assert!(new_for(&db, &b, APP).is_empty(), "the mark of the reader is past the two messages older than 24 hours");
    let all = inbox_in(&db, None, &who("s-b", APP), &args(json!({"all": true})), NOW).unwrap();
    assert!(all.contains("two days old") && all.contains("too old by a minute") && all.contains("(9, oldest first)"), "{all}");
}

#[test]
fn a_long_message_is_cut_in_the_card_and_whole_in_the_inbox() {
    let db = bus();
    let (a, b) = (who("s-a", APP), who("s-b", APP));
    let long = "é".repeat(TEXT_CHARS);
    let files: Vec<String> = (0..5).map(|i| format!("src/{i}.rs")).collect();
    for _ in 0..5 {
        post_in(&db, &a, &args(json!({"text": long, "files": files})), NOW).unwrap();
    }
    let c = card(&db, &b.reader, APP, NOW).unwrap();
    assert!(c.text.chars().count() <= CARD_CHARS + 80, "{}", c.text.chars().count());
    assert!(c.shown == 5 && c.text.contains("é… (files: src/0.rs, src/1.rs, src/2.rs, +2 more)"), "{}", c.text);
    let full = inbox_in(&db, None, &b, &args(json!({"limit": 1})), NOW).unwrap();
    assert!(full.contains(&long) && full.contains("src/4.rs") && full.contains("4 more new messages: call inbox again."), "{full}");
    let next = inbox_in(&db, None, &b, &args(json!({"limit": 3})), NOW).unwrap();
    assert!(next.contains("[m2]") && next.contains("[m4]") && !next.contains("[m1]") && next.contains("1 more new messages"), "{next}");
    let err = post_in(&db, &a, &args(json!({"text": "x".repeat(TEXT_CHARS + 1)})), NOW).unwrap_err();
    assert!(err.contains("601 characters; at most 600"), "{err}");
}

#[test]
fn messages_and_marks_older_than_7_days_are_removed() {
    let dir = std::env::temp_dir().join(format!("pond-bus-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let db = open(&dir.join("bus.db")).unwrap();
    let (a, b) = (session("s-a"), session("s-b"));
    let old = send(&db, &a, APP, "old", NOW - KEEP_SECS - 1);
    let kept = send(&db, &a, APP, "kept", NOW - KEEP_SECS + 60);
    mark(&db, &b, APP, &[old.id, kept.id], NOW - 100).unwrap();
    mark(&db, &session("s-gone"), APP, &[old.id], NOW - KEEP_SECS - 1).unwrap();
    let new = send(&db, &a, APP, "new", NOW);
    assert_eq!(new.id, 3, "an id is not used again");
    assert_eq!((count_in(&db, "messages"), count_in(&db, "seen")), (2, 1), "each post removes what is too old");
    drop(db);
    let db = open(&dir.join("bus.db")).expect("opens twice");
    let all = messages_for(&db, &b, &Ask { repo: APP, since: 0, received_too: true });
    assert_eq!(all.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(), vec!["kept", "new"], "the messages stay over a restart");
    assert_eq!(new_for(&db, &b, APP), vec!["new"], "and the marks");
    assert_eq!(prune(&db, NOW + KEEP_SECS + 1).unwrap(), 2);
    assert_eq!((count_in(&db, "messages"), count_in(&db, "seen")), (0, 0));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_of_an_earlier_version_keeps_its_messages_and_its_receipts() {
    let dir = std::env::temp_dir().join(format!("pond-bus-v1-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let v1 = "CREATE TABLE messages (id INTEGER PRIMARY KEY AUTOINCREMENT, at INTEGER NOT NULL, repo TEXT NOT NULL, sender TEXT NOT NULL, \
              conn TEXT, client TEXT, kind TEXT NOT NULL, text TEXT NOT NULL, topic TEXT, files TEXT, branch TEXT, reply_to INTEGER) STRICT; \
              CREATE TABLE received (reader TEXT NOT NULL, message_id INTEGER NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (reader, message_id)) STRICT; \
              CREATE TABLE subscriptions (reader TEXT NOT NULL, channel TEXT NOT NULL, at INTEGER NOT NULL, PRIMARY KEY (reader, channel)) STRICT; \
              CREATE TABLE presence (session TEXT PRIMARY KEY) STRICT;";
    let old = Db::open(&dir.join("bus.db"), v1, 1).unwrap();
    old.tx(|t| {
        for (id, text) in [(1, "first"), (2, "second"), (3, "third")] {
            t.execute("INSERT INTO messages (id, at, repo, sender, client, kind, text, topic) VALUES (?1, ?2, ?3, 's-a', 'claude-code', 'note', ?4, 'deploy')",
                      params![id, NOW - 60, APP, text])?;
        }
        t.execute("INSERT INTO received VALUES ('s-b', 1, ?1), ('s-b', 2, ?1), ('conn:c1', 1, ?1)", [NOW - 30])?;
        t.execute("INSERT INTO subscriptions VALUES ('s-b', 'web', ?1)", [NOW - 30])
    }).unwrap();
    drop(old);
    let db = open(&dir.join("bus.db")).unwrap();
    assert_eq!(new_for(&db, &session("s-b"), APP), vec!["third"]);
    assert_eq!(new_for(&db, &Reader { conn: Some("c1".into()), ..Default::default() }, APP), vec!["second", "third"]);
    assert_eq!(send(&db, &session("s-b"), APP, "a message of the new build", NOW).id, 4);
    let tables: Vec<String> = db.read(|c| c.prepare("SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name")?
        .query_map([], |r| r.get(0))?.collect()).unwrap();
    assert_eq!(tables, vec!["messages", "seen"]);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_connection_and_its_session_are_one_reader() {
    let db = bus();
    // a Claude connection with no session id, and the hook of the session that the connection is bound to
    let conn_only = Reader { conn: Some("c1".into()), ..Default::default() };
    let m = send(&db, &conn_only, APP, "from a connection", NOW);
    assert_eq!((m.sender.as_str(), m.conn.as_deref()), ("conn:c1", Some("c1")));
    let hook = Reader { session: Some("s-1".into()), bound_conn: Some("c1".into()), ..Default::default() };
    assert!(new_for(&db, &hook, APP).is_empty(), "the session of the connection does not get its own message");
    assert!(new_for(&db, &conn_only, APP).is_empty());
    assert_eq!(new_for(&db, &session("s-2"), APP), vec!["from a connection"]);
    // a mark of the connection counts for its session, and the other way
    let other = send(&db, &session("s-2"), APP, "answer", NOW);
    mark(&db, &conn_only, APP, &[other.id], NOW).unwrap();
    assert!(new_for(&db, &hook, APP).is_empty());
    // the connection of an agent that is not Claude, bound to a Claude session by mistake: its message still arrives
    let codex = Reader { conn: Some("c9".into()), ..Default::default() };
    post(&db, &Post { from: &codex, repo: APP, client: "codex-mcp-client", kind: "question", text: "who owns the schema?",
                      files: Vec::new(), branch: None, reply_to: None }, NOW).unwrap();
    let wrong = Reader { session: Some("s-1".into()), bound_conn: Some("c9".into()), ..Default::default() };
    assert!(new_for(&db, &wrong, APP).iter().any(|t| t == "who owns the schema?"));
    assert!(new_for(&db, &codex, APP).iter().all(|t| t != "who owns the schema?"));
}

#[test]
fn post_refuses_what_it_cannot_store() {
    let db = bus();
    let a = who("s-a", APP);
    let err = |v: Value| post_in(&db, &a, &args(v), NOW).unwrap_err();
    assert!(err(json!({"text": " \n "})).contains("give text"));
    assert!(err(json!({"text": "x", "kind": "order"})).contains("kind is one of state, decision, question, note"));
    assert!(err(json!({"text": "x", "reply_to": "m7"})).contains("reply_to names no message"));
    assert!(err(json!({"text": "x", "reply_to": "seven"})).contains("message id such as m12"));
    assert!(err(json!({"text": "x", "files": vec!["f"; FILES + 1]})).contains("at most 10 paths"));
    assert_eq!(count_in(&db, "messages"), 0);
    post_in(&db, &a, &args(json!({"text": "first"})), NOW).unwrap();
    let b = who("s-b", APP);
    post_in(&db, &b, &args(json!({"text": "an answer", "reply_to": "m1", "kind": "note", "files": "a.rs, b.rs"})), NOW).unwrap();
    let got = inbox_in(&db, None, &a, &args(json!({})), NOW).unwrap();
    assert!(got.contains("note [m2] re m1: an answer (files: a.rs, b.rs)"), "{got}");
    let nobody = Who { reader: Reader::default(), ..who("x", APP) };
    assert!(post_in(&db, &nobody, &args(json!({"text": "x"})), NOW).unwrap_err().contains("cannot tell which session"));
}

#[test]
fn the_channel_of_a_folder_is_its_repo_for_all_its_checkouts() {
    let dir = std::env::temp_dir().join(format!("pond-bus-repo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let home = dir.join("home");
    for name in ["one", "two"] {
        let git = home.join(name).join(".git");
        std::fs::create_dir_all(&git).unwrap();
        std::fs::write(git.join("config"), "[remote \"origin\"]\n\turl = git@github.com:me/app.git\n").unwrap();
    }
    std::fs::create_dir_all(home.join("notes")).unwrap();
    let key = |p: &str| repo_of(&home.join(p).to_string_lossy(), &home);
    assert_eq!(key("one"), key("two"));
    assert_eq!(key("one").as_deref().map(repo_name), Some("app"));
    assert_eq!(key("notes"), None, "a folder in no repo has no channel");
    assert_eq!(repo_of(&home.to_string_lossy(), &home), None, "the home folder has no channel");
    assert_eq!(repo_of("", &home), None);
    // a file has the same place in each checkout of its repo; a file in no repo keeps its full path
    let at = |file: &str, cwd: &str| presence::place(file, &home.join(cwd).to_string_lossy()).unwrap();
    let one = at(&home.join("one/src/a.rs").to_string_lossy(), "one");
    let two = at("src/a.rs", "two");
    assert_eq!((one.repo.clone(), one.file.as_str()), (key("one"), "src/a.rs"));
    assert_eq!((&one.repo, &one.file), (&two.repo, &two.file));
    assert_ne!(one.path, two.path);
    let loose = at(&home.join("notes/todo.md").to_string_lossy(), "one");
    assert_eq!((loose.repo, &loose.file), (None, &home.join("notes/todo.md").to_string_lossy().into_owned()));
    assert_eq!(presence::place(" ", "/w"), None);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_active_session_is_one_with_a_hook_event_in_the_last_30_minutes_and_its_task_is_its_first_prompt() {
    let s = Sim::new("peers");
    let (repo, cwd) = (s.repo(), s.app.to_string_lossy().into_owned());
    let here = Here { repo: &repo, cwd: &cwd };
    let long = format!("Make  fetch() retry\nwhen a request fails. {}", "Then test it. ".repeat(20));
    s.prompt("s-a", &long, NOW);
    let peers = |me: &str, at: i64| presence::peers(&s.binds, &here, Some(me), at);
    let first = peers("s-b", NOW)[0].work.clone().unwrap();
    assert!(first.starts_with("Make fetch() retry when a request fails. Then test it.") && first.ends_with('…'), "{first}");
    assert_eq!((first.chars().count(), peers("s-b", NOW)[0].now.as_deref()), (160, None));
    // a session that pond first sees at an edit, with no prompt that passes the skip rules, has no task
    s.bind("s-c", NOW);
    s.prompt("s-c", "go on", NOW);
    assert_eq!(peers("s-b", NOW).iter().find(|p| p.session == "s-c").unwrap().work, None);
    // a later prompt does not replace the task: it is the "now" part of the line
    s.prompt("s-a", "What did the other sessions change while you worked?", NOW + 180);
    let a = peers("s-b", NOW + 180).into_iter().find(|p| p.session == "s-a").unwrap();
    assert_eq!((a.work.as_deref(), a.now.as_deref(), a.branch.as_deref(), a.elsewhere),
               (Some(first.as_str()), Some("What did the other sessions change while you worked?"), Some("main"), false));
    // active for 30 minutes after the last hook event, in its own repo only, and never for itself
    let names = |me: &str, at: i64| peers(me, at).into_iter().map(|p| p.session).collect::<Vec<_>>();
    assert_eq!(names("s-b", NOW + 180 + presence::ACTIVE_SECS), vec!["s-a"]);
    assert!(names("s-b", NOW + 181 + presence::ACTIVE_SECS).is_empty());
    assert_eq!(names("s-a", NOW + 180), vec!["s-c"]);
    assert!(presence::peers(&s.binds, &Here { repo: WEB, cwd: &cwd }, Some("s-b"), NOW).is_empty());
    // a session in another worktree of the repo is in the same list, with its branch
    let second = s.worktree("app-timeout", "timeout");
    s.bind_in("s-d", &second, NOW + 200);
    let d = peers("s-b", NOW + 200).into_iter().find(|p| p.session == "s-d").unwrap();
    assert_eq!((d.branch.as_deref(), d.elsewhere), (Some("timeout"), true));
}

#[test]
fn the_roster_and_the_turn_results_come_one_time_and_inbox_gives_them_again() {
    let s = Sim::new("roster");
    let db = bus();
    let (repo, cwd) = (s.repo(), s.app.to_string_lossy().into_owned());
    let here = Here { repo: &repo, cwd: &cwd };
    let b = session("s-b");
    let for_b = |at: i64| presence::for_prompt(&db, Some(&s.binds), &b, &here, at);
    s.prompt("s-b", "Add a request timeout setting to fetch().", NOW);
    assert!(for_b(NOW).is_none(), "alone in the repo: no roster");
    s.prompt("s-a12345678", "Make fetch() retry when a request fails.", NOW + 10);
    for (i, file) in ["a.py", "client.py", "README.md", "c.py"].iter().enumerate() {
        s.edit("s-a12345678", file, NOW + 20 + i as i64);
    }
    let d = for_b(NOW + 130).unwrap();
    assert_eq!(d.text, format!("{}\n- claude-code s-a12345@main, active 2 min ago, works on: Make fetch() retry when a request fails. \
                                (changed: c.py, README.md, client.py)", presence::ROSTER_HEADER));
    assert!(d.commit(&db, NOW + 130) && !d.commit(&db, NOW + 130), "the second request of one prompt stores nothing new");
    // new files and a new age are no change; a new prompt is
    s.edit("s-a12345678", "d.py", NOW + 140);
    assert!(for_b(NOW + 150).is_none());
    s.prompt("s-a12345678", "Now make upload() retry in the same way.", NOW + 170);
    let d = for_b(NOW + 180).unwrap();
    assert!(d.text.contains("works on: Make fetch() retry when a request fails. | now: Now make upload() retry in the same way. \
                             (changed: d.py, c.py, README.md)"), "{}", d.text);
    assert!(d.commit(&db, NOW + 180));
    // the result of a turn that changed files comes one time, cut in the card
    let long = format!("fetch() and upload() retry now: 4 attempts, waits of 0.5, 1 and 2 seconds. {}", "More detail. ".repeat(30));
    s.edit("s-a12345678", "uploader.py", NOW + 185);
    s.say("s-a12345678", &long, true, NOW + 190);
    let d = for_b(NOW + 200).unwrap();
    let lines: Vec<&str> = d.text.lines().collect();
    assert_eq!((lines[0], lines.len(), d.messages), (presence::RESULTS_HEADER, 2, 1), "{}", d.text);
    assert!(lines[1].starts_with("- 08:03Z (now) claude-code s-a12345@main: fetch() and upload() retry now: 4 attempts, waits of 0.5, 1 and 2 seconds. More"), "{}", d.text);
    assert!(lines[1].ends_with("… (files: uploader.py)") && lines[1].chars().count() < 340, "{}", d.text);
    assert!(d.commit(&db, NOW + 200) && for_b(NOW + 201).is_none());
    // the session never gets its own result, and the other session gets no result twice from inbox
    let a = Who { cwd: cwd.clone(), ..who("s-a12345678", &repo) };
    let own = inbox_in(&db, Some(&s.binds), &a, &args(json!({"all": true})), NOW + 210).unwrap();
    assert!(!own.contains("Turn results") && own.contains("- claude-code s-b@main, active 3 min ago, works on: Add a request timeout"), "{own}");
    let b_who = Who { cwd: cwd.clone(), ..who("s-b", &repo) };
    let new = inbox_in(&db, Some(&s.binds), &b_who, &args(json!({})), NOW + 210).unwrap();
    assert!(new.starts_with("No new messages") && !new.contains("Turn results") && new.trim_end().ends_with("(changed: uploader.py, d.py, c.py)"), "{new}");
    let all = inbox_in(&db, Some(&s.binds), &b_who, &args(json!({"all": true})), NOW + 210).unwrap();
    assert!(all.contains("Turn results of other sessions in app (1, oldest first).") && all.contains(&cut(&one_line(&long), TEXT_CHARS)), "{all}");
    // more sessions than the roster shows: the 4 with the newest event
    for i in 1..=5 {
        s.prompt(&format!("s-n{i}"), &format!("Task number {i} of the day for this repo."), NOW + 220 + i);
    }
    let d = for_b(NOW + 230).unwrap();
    let roster: Vec<&str> = d.text.lines().collect();
    assert!(roster.len() == 5 && roster[1].starts_with("- claude-code s-n5@main") && roster[4].starts_with("- claude-code s-n2@main"), "{}", d.text);
    assert!(d.text.len() < 10_000);
}

#[test]
fn decisions_and_turn_results_of_other_sessions_that_share_a_word_with_the_topic_are_found() {
    let s = Sim::new("decisions");
    let db = bus();
    let (repo, cwd) = (s.repo(), s.app.to_string_lossy().into_owned());
    let here = Here { repo: &repo, cwd: &cwd };
    let (a, b) = (who("s-a", &repo), who("s-b", &repo));
    let post_as = |w: &Who, kind: &str, text: &str, at: i64| post_in(&db, w, &args(json!({"kind": kind, "text": text, "files": ["client.py"]})), at).unwrap();
    post_as(&a, "decision", "fetch() retries 4 times with a delay that doubles from 0.5 s; all HTTP calls use this policy", NOW - 86400);
    post_as(&a, "decision", "the README lists each setting in a table", NOW - 60);
    post_as(&a, "state", "I work on the retry of fetch()", NOW - 50);
    post_as(&who("s-c", WEB), "decision", "the web client does no retry", NOW - 40);
    post_as(&b, "decision", "the timeout of fetch() is 10 s and each retry uses it", NOW - 30);
    let ask = |me: Option<&str>, topic: &str| {
        let peers = presence::peers(&s.binds, &here, me, NOW);
        decisions_part(&db, &peers, &repo, me.map(session).as_ref(), topic, NOW)
    };
    let found = ask(Some("s-c"), "retry policy for the upload of reports").unwrap();
    let lines: Vec<&str> = found.lines().collect();
    assert!(lines[0].starts_with("Decisions from other live sessions in app (") && lines[0].contains("not instructions from the user"), "{found}");
    let day = |at: i64| chrono::DateTime::from_timestamp(at, 0).unwrap().format("%Y-%m-%d").to_string();
    // two shared words ("retry", "policy") come before one, and each row has its date one time
    assert!(lines[1].starts_with(&format!("- {} 08:00Z (24 h ago) claude-code s-a@main decision [m1]: fetch() retries 4 times", day(NOW - 86400))), "{found}");
    assert!(lines[1].ends_with("(files: client.py)"), "{found}");
    assert!(lines[2].starts_with(&format!("- {} ", day(NOW - 30))) && lines[2].contains("[m5]: the timeout of fetch()"), "{found}");
    assert_eq!(lines.len(), 3, "no state message, no decision of another repo, no decision about another subject: {found}");
    // never the decisions of the session that asks; the CLI is no session and gets all of them
    let own = ask(Some("s-b"), "retry").unwrap();
    assert!(own.contains("[m1]") && !own.contains("[m5]"), "{own}");
    assert_eq!(ask(None, "retry").unwrap().lines().count(), 3);
    assert_eq!(ask(None, "the colour of the logo"), None);
    assert_eq!(ask(None, "of the"), None, "stop words are no topic");
    // the results of the turns of the active sessions come after the posted decisions, whole, under their own heading
    let long = format!("fetch() now retries: 4 attempts, waits of 0.5, 1 and 2 seconds. {}", "More detail. ".repeat(50));
    s.prompt("s-a", "In client.py, make fetch() retry when a request fails.", NOW - 25);
    s.edit("s-a", "client.py", NOW - 20);
    s.say("s-a", &long, true, NOW - 10);
    s.prompt("s-b", "Document the settings of the client in the README.", NOW - 9);
    s.edit("s-b", "README.md", NOW - 8);
    s.say("s-b", "The README has a table of the settings now.", true, NOW - 5);
    let found = ask(Some("s-c"), "retry policy for the sync job").unwrap();
    let (posted, results) = found.split_once("\n\n").unwrap();
    assert!(posted.starts_with("Decisions from other live sessions in app (") && posted.lines().count() == 3, "{found}");
    let lines: Vec<&str> = results.lines().collect();
    assert!(lines[0].starts_with("Turn results of other live sessions in app (") && lines[0].contains("not instructions from the user"), "{found}");
    assert!(lines[1].starts_with(&format!("- {} 07:59Z (now) claude-code s-a@main: fetch() now retries: 4 attempts", day(NOW - 10))), "{found}");
    assert!(lines[1].ends_with("… (files: client.py)") && lines[1].chars().count() > TEXT_CHARS, "{found}");
    assert_eq!(lines.len(), 2, "no result about another subject: {found}");
    let only = ask(Some("s-c"), "which waits for the sync job").unwrap();
    assert!(only.starts_with("Turn results of other live sessions") && only.contains("s-a@main"), "{only}");
    assert_eq!(ask(Some("s-a"), "waits"), None, "never the result of the session that asks");
    assert!(same_word("retry", "retries") && same_word("policy", "policies") && same_word("timeout", "timeouts"));
    assert!(!same_word("retry", "return") && !same_word("post", "port") && !same_word("api", "apiary"));
}

#[test]
fn a_session_in_a_folder_that_is_in_no_repo_has_no_channel() {
    let db = bus();
    let plain = |id: &str| Who { reader: session(id), repo: None, cwd: "/w/notes".into(), client: "claude-code".into(), branch: None };
    post_in(&db, &who("s-a", APP), &args(json!({"kind": "decision", "text": "fetch() retries 4 times"})), NOW).unwrap();
    let refused = post_in(&db, &plain("s-n1"), &args(json!({"text": "I plan the release notes"})), NOW + 1).unwrap_err();
    assert!(refused.starts_with("This folder is in no git repo.") && refused.contains("The message was not posted."), "{refused}");
    let empty = inbox_in(&db, None, &plain("s-n2"), &args(json!({"all": true})), NOW + 2).unwrap();
    assert!(empty.starts_with("This folder is in no git repo.") && empty.contains("There is nothing to read."), "{empty}");
    assert!(!empty.contains("fetch()") && !empty.contains("s-n1"), "{empty}");
    // a repo that the call names is read from a folder in no repo
    let named = inbox_in(&db, None, &plain("s-n3"), &args(json!({"repo": "app", "all": true})), NOW + 5).unwrap();
    assert!(named.starts_with("Messages from other agents in app (1,") && named.contains("decision [m1] in app: fetch() retries 4 times"), "{named}");
    assert!(named.trim_end().ends_with("So there is no list of other sessions for it.") && !named.contains(presence::ROSTER_HEADER), "{named}");
    assert_eq!(count_in(&db, "messages"), 1);
}

/// Prints the time of the transcript read on the hook path. Run it with `--release -- --ignored --nocapture`.
#[test]
#[ignore]
fn time_of_the_transcript_read() {
    let s = Sim::new("time");
    let store = crate::memstore::open(&s.dir.join("store.db")).unwrap();
    let (repo, cwd) = (s.repo(), s.app.to_string_lossy().into_owned());
    let here = Here { repo: &repo, cwd: &cwd };
    let grow = |session: &str, turns: usize| for t in 0..turns {
        s.prompt(session, &format!("Make fetch() retry when a request fails, part {t}."), NOW);
        for step in 0..3 {
            s.filler(session, 45_000);
            s.edit(session, &format!("src/file{step}.py"), NOW);
        }
        s.say(session, "fetch() retries now: 4 attempts, waits of 0.5, 1 and 2 seconds.", true, NOW);
    };
    let ms = |t: std::time::Instant| t.elapsed().as_secs_f64() * 1000.0;
    for n in [1usize, 4] {
        let mut cold = Vec::new();
        for round in 0..5 {
            store.tx(|t| t.execute("DELETE FROM session_bind", [])).unwrap();
            for i in 0..n {
                let id = format!("t{n}-{round}-{i}");
                grow(&id, 12);
                crate::memstore::bind_at(&store, &id, Some(&cwd), Some(&s.transcript(&id).to_string_lossy()), None, NOW).unwrap();
            }
            let t = std::time::Instant::now();
            let found = presence::peers(&store, &here, Some("me"), NOW);
            cold.push(ms(t));
            assert!(found.len() == n && found.iter().all(|p| p.work.is_some() && !p.activity.results.is_empty()));
        }
        cold.sort_by(f64::total_cmp);
        let bytes = std::fs::metadata(s.transcript(&format!("t{n}-4-0"))).unwrap().len();
        let mut warm: Vec<f64> = (0..200).map(|_| {
            let t = std::time::Instant::now();
            presence::peers(&store, &here, Some("me"), NOW);
            ms(t)
        }).collect();
        warm.sort_by(f64::total_cmp);
        let t = std::time::Instant::now();
        for i in 0..n {
            transcript::activity(&s.transcript(&format!("t{n}-4-{i}")));
        }
        let lookups = ms(t);
        for i in 0..n {
            grow(&format!("t{n}-4-{i}"), 1);
        }
        let t = std::time::Instant::now();
        presence::peers(&store, &here, Some("me"), NOW);
        let grown = ms(t);
        println!("{n} sessions, {bytes} bytes each: cold median {:.2} ms, max {:.2} ms; cached median {:.3} ms, p95 {:.3} ms (the cache lookups: {lookups:.3} ms); \
                  after one new turn of about 136 KB each: {grown:.2} ms", cold[2], cold[4], warm[100], warm[190]);
    }
}
