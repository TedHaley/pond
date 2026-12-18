use std::path::PathBuf;
use std::sync::Arc;

use index::{Config, Embed};
use serde_json::json;
use store::rusqlite::params;

use super::*;

struct Flat;

impl Embed for Flat {
    fn embed(&self, texts: &[&str], _query: bool) -> Vec<Vec<f32>> {
        texts.iter().map(|_| vec![1.0; 8]).collect()
    }
    fn dim(&self) -> usize {
        8
    }
}

struct Fixture {
    dir: PathBuf,
    db: Db,
    ix: Index,
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir = std::env::temp_dir().join(format!("pond-todo-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("home")).unwrap();
        let db = memstore::open(&dir.join("store.db")).unwrap();
        let ix = Index::memory(Arc::new(Flat), Config::new(json!({}), dir.join("home"))).unwrap();
        Fixture { dir, db, ix }
    }

    fn thought(&self, id: &str, name: &str, session: &str) {
        let at = "2026-12-18T10:00:00Z";
        self.ix.db.tx(|t| {
            t.execute("INSERT INTO thoughts (id, name, auto_name, started, updated, n_sessions, n_exchanges) VALUES (?1, ?2, ?2, ?3, ?3, 1, 1)",
                      params![id, name, at])?;
            t.execute("INSERT INTO thought_parts (thought_id, session_id, a, z, started, updated) VALUES (?1, ?2, 0, 3, ?3, ?3)",
                      params![id, format!("claude:{session}"), at])?;
            Ok(())
        }).unwrap();
    }

    fn cwd(&self) -> String {
        self.dir.join("home/work").to_string_lossy().into_owned()
    }

    /// A todo with a due value as `due_of` reads it at `now`.
    fn add(&self, text: &str, due: &str, now: i64, session: Option<&str>) -> i64 {
        let (d, at) = due_of(due, now).unwrap().map_or((None, None), |(d, at)| (Some(d), at));
        let thought = session.and_then(|s| self.ix.session_thought(&format!("claude:{s}")));
        self.db.tx(|t| {
            t.execute("INSERT INTO todo (at, text, due, due_at, session_id, thought_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                      params![now, text, d, at, session, thought])?;
            Ok(t.last_insert_rowid())
        }).unwrap()
    }
}

fn args(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

/// A local time as seconds.
fn ts(v: &str) -> i64 {
    local_ts(NaiveDateTime::parse_from_str(v, "%Y-%m-%d %H:%M").unwrap()).unwrap()
}

#[test]
fn a_store_with_the_first_todo_table_gets_the_later_columns() {
    let dir = std::env::temp_dir().join(format!("pond-todo-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    {
        let c = rusqlite::Connection::open(&path).unwrap();
        c.execute_batch("CREATE TABLE todo (id INTEGER PRIMARY KEY, at INTEGER NOT NULL, text TEXT NOT NULL, due TEXT, \
                         session_id TEXT, thought_id TEXT, cwd TEXT, branch TEXT, status TEXT NOT NULL DEFAULT 'open', \
                         closed_at INTEGER, closed_session TEXT, reason TEXT) STRICT;").unwrap();
    }
    let db = memstore::open(&path).unwrap();
    let cols: Vec<String> = db.read(|c| c.prepare("SELECT name FROM pragma_table_info('todo')")?.query_map([], |r| r.get(0))?.collect()).unwrap();
    assert!(cols.contains(&"due_at".to_string()) && cols.contains(&"notified_at".to_string()), "{cols:?}");
    drop(db);
    memstore::open(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn add_tags_the_session_and_its_thought_and_list_shows_the_links() {
    let f = Fixture::new("add");
    f.thought("th_li", "LinkedIn graph", "s-1");
    let cwd = f.cwd();
    let c = Caller { cwd: &cwd, conn: "c1", session: Some("s-1") };
    let r = todo_in(&f.db, &f.ix, &args(json!({"action": "add", "text": "wait for the LinkedIn export email", "due": "2h"})), &c).unwrap();
    assert_eq!((r["id"].as_str(), r["thought"].as_str(), r["session"].as_str()), (Some("t1"), Some("th_li"), Some("s-1")));
    assert_eq!(r["all_day"], false);
    assert!(r["due"].as_str().unwrap().contains(", in 2 h"), "{r}");
    let out = todo_in(&f.db, &f.ix, &args(json!({})), &c).unwrap();
    let out = out.as_str().unwrap();
    assert!(out.starts_with("1 open todo, due first:"), "{out}");
    assert!(out.contains("- t1 wait for the LinkedIn export email (due "), "{out}");
    assert!(out.contains("\"LinkedIn graph\" pond://thought/th_li") && out.contains("pond://session/claude:s-1"), "{out}");
    assert!(out.contains("~/work"), "the folder is shown from home: {out}");
}

#[test]
fn due_takes_days_and_times() {
    let now = ts("2026-12-18 12:00");
    let day_only = |v: &str| due_of(v, now).unwrap().map(|(d, at)| (d, at.is_none()));
    assert_eq!(due_of("", now).unwrap(), None);
    assert_eq!(day_only("2027-01-05"), Some(("2027-01-05".into(), true)));
    assert_eq!(day_only("tomorrow"), Some(("2026-12-19".into(), true)));
    assert_eq!(day_only("3d"), Some(("2026-12-21".into(), true)));
    assert_eq!(day_only("2W"), Some(("2027-01-01".into(), true)));
    assert_eq!(due_of("2026-12-19 14:30", now).unwrap(), Some(("2026-12-19".into(), Some(ts("2026-12-19 14:30")))));
    assert_eq!(due_of("2026-12-19T14:30", now).unwrap(), Some(("2026-12-19".into(), Some(ts("2026-12-19 14:30")))));
    assert_eq!(due_of("tomorrow 9am", now).unwrap(), Some(("2026-12-19".into(), Some(ts("2026-12-19 09:00")))));
    assert_eq!(due_of("today 17:30", now).unwrap(), Some(("2026-12-18".into(), Some(ts("2026-12-18 17:30")))));
    assert_eq!(due_of("today 5:15pm", now).unwrap().unwrap().1, Some(ts("2026-12-18 17:15")));
    assert_eq!(due_of("30m", now).unwrap().unwrap().1, Some(now + 1800));
    assert_eq!(due_of("2h", now).unwrap().unwrap().1, Some(now + 7200));
    assert_eq!(due_of("2026-12-19T14:30:00Z", now).unwrap().unwrap().1,
               Some(chrono::DateTime::parse_from_rfc3339("2026-12-19T14:30:00Z").unwrap().timestamp()));
    assert_eq!(due_of("tomorrow 12am", now).unwrap().unwrap().1, Some(ts("2026-12-19 00:00")));
    assert_eq!(due_of("tomorrow 12:30 pm", now).unwrap().unwrap().1, Some(ts("2026-12-19 12:30")));
    for bad in ["-1d", "soon", "tomorrow noonish", "5y", "today 9", "today 13pm", "today 25:00"] {
        assert!(due_of(bad, now).unwrap_err().starts_with("due is "), "{bad}");
    }
}

#[test]
fn the_label_says_all_day_or_the_time() {
    let now = ts("2026-12-18 12:00");
    let label = |due: &str| due_label(&{
        let (d, at) = due_of(due, ts("2026-12-17 08:00")).unwrap().unwrap();
        Todo { due: Some(d), due_at: at, ..Default::default() }
    }, now).unwrap();
    assert_eq!(label("2026-12-18"), "today, all day");
    assert_eq!(label("2026-12-17"), "2026-12-17, all day, overdue");
    assert_eq!(label("2026-12-20"), "2026-12-20, all day");
    assert_eq!(label("2026-12-18 12:12"), "today at 12:12, in 12 min");
    assert_eq!(label("2026-12-18 09:00"), "today at 09:00, 3 h overdue");
    assert_eq!(label("2026-12-20 10:00"), "2026-12-20 at 10:00, in 1 d");
}

#[test]
fn a_thought_holds_many_todos_and_due_ones_come_first() {
    let f = Fixture::new("order");
    let now = ts("2026-12-18 12:00");
    f.add("import Connections.csv", "", now, None);
    f.add("check the graph", "2026-12-20", now, None);
    f.add("call at two", "2026-12-20 14:00", now, None);
    f.add("all day before", "2026-12-19", now, None);
    let ids: Vec<i64> = rows(&f.db, false, 10).iter().map(|t| t.id).collect();
    assert_eq!(ids, vec![4, 2, 3, 1], "by day, an all-day todo before the timed ones of its day, undated last");
}

#[test]
fn done_and_drop_close_a_todo_once_and_all_shows_it() {
    let f = Fixture::new("close");
    let cwd = f.cwd();
    let c = Caller { cwd: &cwd, conn: "c1", session: None };
    todo_in(&f.db, &f.ix, &args(json!({"action": "add", "text": "a"})), &c).unwrap();
    todo_in(&f.db, &f.ix, &args(json!({"action": "add", "text": "b"})), &c).unwrap();
    let r = todo_in(&f.db, &f.ix, &args(json!({"action": "done", "id": "t1", "reason": "imported"})), &c).unwrap();
    assert_eq!(r["status"], "done");
    todo_in(&f.db, &f.ix, &args(json!({"action": "drop", "id": "2"})), &c).unwrap();
    let again = todo_in(&f.db, &f.ix, &args(json!({"action": "done", "id": "t1"})), &c).unwrap_err();
    assert!(again.contains("already done"), "{again}");
    assert!(todo_in(&f.db, &f.ix, &args(json!({"action": "done", "id": "t9"})), &c).unwrap_err().contains("no todo t9"));
    assert_eq!(list(&f.db, &f.ix, &Map::new()), "No open todos.");
    let all = list(&f.db, &f.ix, &args(json!({"all": true})));
    assert!(all.contains("- t1 a [done ") && all.contains(": imported]") && all.contains("- t2 b [dropped "), "{all}");
}

#[test]
fn add_refuses_what_it_cannot_store() {
    let f = Fixture::new("refuse");
    let cwd = f.cwd();
    let c = Caller { cwd: &cwd, conn: "c1", session: None };
    let e = |v: Value| todo_in(&f.db, &f.ix, &args(v), &c).unwrap_err();
    assert!(e(json!({"action": "add"})).contains("needs text"));
    assert!(e(json!({"action": "add", "text": "x".repeat(301)})).contains("at most 300"));
    assert!(e(json!({"action": "add", "text": "x", "due": "soon"})).starts_with("due is "));
    assert!(e(json!({"action": "add", "text": "x", "thought": "th_nope"})).contains("no thought th_nope"));
    assert!(e(json!({"action": "snooze"})).contains("action is add, list, done or drop"));
    let r = todo_in(&f.db, &f.ix, &args(json!({"action": "add", "text": "loose"})), &c).unwrap();
    assert!(r["note"].as_str().unwrap().contains("no link"), "an untagged todo says so");
}

#[test]
fn a_timed_todo_is_due_from_its_heads_up_and_an_all_day_one_all_day() {
    let f = Fixture::new("due");
    let added = ts("2026-12-17 08:00");
    f.add("all day", "2026-12-18", added, None);
    f.add("call", "2026-12-18 15:00", added, None);
    f.add("tomorrow", "2026-12-19", added, None);
    let ids = |now: &str| due(&f.db, ts(now)).iter().map(|t| t.id).collect::<Vec<_>>();
    assert_eq!(ids("2026-12-17 23:59"), Vec::<i64>::new());
    assert_eq!(ids("2026-12-18 00:01"), vec![1]);
    assert_eq!(ids("2026-12-18 14:44"), vec![1]);
    assert_eq!(ids("2026-12-18 14:45"), vec![1, 2], "15 min before its time");
    assert_eq!(ids("2026-12-19 08:00"), vec![1, 2, 3]);
}

#[test]
fn the_due_card_shows_each_due_todo_once_a_day_for_each_session() {
    let f = Fixture::new("card");
    f.thought("th_li", "LinkedIn graph", "s-1");
    let added = ts("2026-12-01 08:00");
    for (text, due) in [("late", "2026-12-10"), ("today", "2026-12-18"), ("call", "2026-12-18 12:10"), ("later", "2026-12-25"), ("no date", "")] {
        f.add(text, due, added, Some("s-1"));
    }
    let now = ts("2026-12-18 12:00");
    let (card, ids) = due_card(&f.db, Some(&f.ix), "s-9", now).unwrap();
    assert_eq!(ids, vec![1, 2, 3]);
    assert!(card.contains("- t1 late (due 2026-12-10, all day, overdue) · pond://thought/th_li"), "{card}");
    assert!(card.contains("- t2 today (due today, all day) ·"), "{card}");
    assert!(card.contains("- t3 call (due today at 12:10, in 10 min) ·"), "{card}");
    assert!(!card.contains("later") && !card.contains("no date"), "{card}");
    assert!(mark_seen(&f.db, "s-9", &ids, now));
    assert!(due_card(&f.db, Some(&f.ix), "s-9", now).is_none(), "the same session does not get it again today");
    assert!(due_card(&f.db, Some(&f.ix), "s-8", now).is_some(), "another session gets it");
    assert_eq!(due_card(&f.db, None, "s-9", ts("2026-12-19 08:00")).unwrap().1, vec![1, 2, 3], "the next day it comes back");
}

#[test]
fn a_due_todo_is_announced_once_with_all_day_or_its_time() {
    let f = Fixture::new("notify");
    f.thought("th_li", "LinkedIn graph", "s-1");
    let added = ts("2026-12-17 08:00");
    f.add("export email", "2026-12-18", added, Some("s-1"));
    f.add("call", "2026-12-18 10:00", added, Some("s-1"));
    f.add("late call", "2026-12-17 16:00", added, None);
    let titles = |now: &str| -> Vec<String> {
        due_unnotified(&f.db, Some(&f.ix), ts(now))["todos"].as_array().unwrap().iter()
            .map(|t| t["title"].as_str().unwrap().to_string()).collect()
    };
    assert_eq!(titles("2026-12-18 07:00"), vec!["Overdue since 16:00: late call"], "an all-day todo waits for 09:00");
    assert_eq!(titles("2026-12-18 09:50"), vec!["Overdue since 16:00: late call", "Today (all day): export email", "At 10:00 (in 10 min): call"]);
    let v = due_unnotified(&f.db, Some(&f.ix), ts("2026-12-18 09:50"));
    let t = &v["todos"][1];
    assert_eq!((t["thought"].as_str(), t["thought_name"].as_str(), t["all_day"].as_bool()), (Some("th_li"), Some("LinkedIn graph"), Some(true)));
    assert_eq!(mark_notified(&f.db, &["t1".into(), "t1".into(), "bad".into()], 1), 1);
    assert_eq!(titles("2026-12-18 09:50"), vec!["Overdue since 16:00: late call", "At 10:00 (in 10 min): call"]);
    assert_eq!(titles("2026-12-19 07:00")[1], "Overdue since 10:00: call");
    let all = due_all(&f.db, None, ts("2026-12-18 09:50"));
    assert_eq!(all["todos"].as_array().unwrap().len(), 3, "the menu lists notified todos too");
}

#[test]
fn the_hook_puts_the_due_card_first_and_skips_subagents() {
    let f = Fixture::new("hook");
    let cwd = f.cwd();
    let now = ts("2026-12-18 12:00");
    f.add("export email", "2026-12-17", now, None);
    let req = json!({"session_id": "s-5", "cwd": cwd, "prompt": "what is next on the import work today"});
    let (code, body) = crate::hook::with_due_todos(204, None, &req, &f.db, None, now);
    let text = body.unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert_eq!(code, 200);
    assert!(text.starts_with("pond todos that are due") && text.contains("- t1 export email (due 2026-12-17, all day, overdue)"), "{text}");
    let other = json!({"hookSpecificOutput": {"hookEventName": "UserPromptSubmit", "additionalContext": "memory card"}});
    let req6 = json!({"session_id": "s-6", "cwd": cwd, "prompt": "what is next on the import work today"});
    let (_, body) = crate::hook::with_due_todos(200, Some(other.clone()), &req6, &f.db, None, now);
    let text = body.unwrap()["hookSpecificOutput"]["additionalContext"].as_str().unwrap().to_string();
    assert!(text.starts_with("pond todos") && text.ends_with("\n\nmemory card"), "{text}");
    let (_, body) = crate::hook::with_due_todos(200, Some(other.clone()), &req6, &f.db, None, now);
    assert_eq!(body, Some(other), "once a day for each session");
    let sub = json!({"session_id": "s-7", "agent_id": "a1", "cwd": cwd, "prompt": "what is next on the import work today"});
    assert_eq!(crate::hook::with_due_todos(204, None, &sub, &f.db, None, now), (204, None));
}
