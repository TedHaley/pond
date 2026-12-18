//! The todo queue: things to follow up on later, each tagged with the thought and session where it was added, so
//! that a later session can list the queue, open the work behind an item, and close it. Unlike `record_state`,
//! which keeps one state for each piece of work, a thought can hold any number of todos, and a todo can stand alone.
//! The table lives in store.db beside the work state, so it survives an index rebuild.
//!
//! A todo is due on a day (all day) or at a time. `due` is always the local date; `due_at` is the time, or NULL
//! for an all-day todo.

use std::path::Path;

use chrono::{Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use index::thoughts::Link;
use index::{Index, family};
use serde_json::{Map, Value, json};
use store::Db;
use store::rusqlite::{self, OptionalExtension, params};

use crate::memstore;
use crate::memtool::Caller;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS todo (
  id INTEGER PRIMARY KEY, at INTEGER NOT NULL, text TEXT NOT NULL, due TEXT, due_at INTEGER,
  session_id TEXT, thought_id TEXT, cwd TEXT, branch TEXT,
  status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open','done','dropped')),
  closed_at INTEGER, closed_session TEXT, reason TEXT, notified_at INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS todo_status ON todo(status, due, at);
CREATE TABLE IF NOT EXISTS todo_seen (
  session_id TEXT NOT NULL, todo_id INTEGER NOT NULL, day TEXT NOT NULL,
  PRIMARY KEY (session_id, todo_id, day)
) STRICT;
";

/// The columns that came after the first `todo` table, with their types.
const LATER_COLUMNS: [(&str, &str); 2] = [("due_at", "INTEGER"), ("notified_at", "INTEGER")];

/// Add the LATER_COLUMNS that a `todo` table made by an earlier build does not have.
pub fn add_columns(c: &rusqlite::Connection) -> rusqlite::Result<()> {
    for (name, ty) in LATER_COLUMNS {
        let has = c.prepare("SELECT 1 FROM pragma_table_info('todo') WHERE name = ?")?.exists([name])?;
        if !has {
            c.execute_batch(&format!("ALTER TABLE todo ADD COLUMN {name} {ty}"))?;
        }
    }
    Ok(())
}

/// The maximum number of characters in a todo's text and in the reason it closed.
const TEXT: usize = 300;
/// `list` shows at most this many items.
const LIST: usize = 50;
/// The prompt hook shows at most this many due todos in one card.
const CARD_ITEMS: usize = 5;
/// A timed todo counts as due this many seconds before its time: the heads-up.
pub const LEAD_SECONDS: i64 = 15 * 60;
/// An all-day todo counts as due for notifications from this local hour of its day. Prompt cards show it all day.
pub const ALL_DAY_NOTIFY_HOUR: u32 = 9;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Todo {
    pub id: i64,
    pub at: i64,
    pub text: String,
    pub due: Option<String>,
    pub due_at: Option<i64>,
    pub session: Option<String>,
    pub thought: Option<String>,
    pub cwd: Option<String>,
    pub status: String,
    pub closed_at: Option<i64>,
    pub reason: Option<String>,
}

const COLS: &str = "id, at, text, due, due_at, session_id, thought_id, cwd, status, closed_at, reason";

fn row(r: &rusqlite::Row) -> rusqlite::Result<Todo> {
    Ok(Todo { id: r.get(0)?, at: r.get(1)?, text: r.get(2)?, due: r.get(3)?, due_at: r.get(4)?, session: r.get(5)?,
              thought: r.get(6)?, cwd: r.get(7)?, status: r.get(8)?, closed_at: r.get(9)?, reason: r.get(10)? })
}

fn s(a: &Map<String, Value>, k: &str) -> String {
    a.get(k).and_then(Value::as_str).map(str::trim).unwrap_or("").to_string()
}

fn one_line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn local(at: i64) -> chrono::DateTime<Local> {
    chrono::DateTime::from_timestamp(at, 0).unwrap_or_default().with_timezone(&Local)
}

fn day(at: i64) -> String {
    local(at).format("%Y-%m-%d").to_string()
}

/// The local date of `now`, as `due` stores it.
pub fn today_of(now: i64) -> String {
    day(now)
}

fn local_ts(d: NaiveDateTime) -> Result<i64, String> {
    Local.from_local_datetime(&d).earliest().map(|t| t.timestamp()).ok_or_else(|| format!("{d} does not exist in the local time zone"))
}

/// A time of day: 17:30, 9am, 9:30 pm, 12pm.
fn time_of(v: &str) -> Option<NaiveTime> {
    let v = v.trim().replace(' ', "");
    let (clock, pm) = match (v.strip_suffix("am"), v.strip_suffix("pm")) {
        (Some(c), _) => (c, Some(false)),
        (_, Some(c)) => (c, Some(true)),
        _ => (v.as_str(), None),
    };
    let (h, m) = clock.split_once(':').map_or((clock, "0"), |(h, m)| (h, m));
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    let h = match pm {
        None => h,
        Some(_) if !(1..=12).contains(&h) => return None,
        Some(false) => h % 12,
        Some(true) => h % 12 + 12,
    };
    if pm.is_none() && !clock.contains(':') {
        return None;
    }
    NaiveTime::from_hms_opt(h, m, 0)
}

/// A due value as (local date, time or None for all day). It takes YYYY-MM-DD (all day), YYYY-MM-DD HH:MM or an
/// RFC 3339 time, `today` or `tomorrow` with an optional time (`tomorrow 9am`, `today 17:30`), 3d or 2w (all day),
/// and 30m or 2h from `now`.
pub fn due_of(v: &str, now: i64) -> Result<Option<(String, Option<i64>)>, String> {
    let v = v.trim().to_lowercase();
    if v.is_empty() {
        return Ok(None);
    }
    let bad = || format!("due is YYYY-MM-DD, YYYY-MM-DD HH:MM, today or tomorrow (with an optional time such as 9am or 17:30), \
                          3d, 2w, 30m or 2h, not {v:?}");
    let timed = |at: i64| Ok(Some((day(at), Some(at))));
    if let Ok(d) = NaiveDate::parse_from_str(&v, "%Y-%m-%d") {
        return Ok(Some((d.format("%Y-%m-%d").to_string(), None)));
    }
    if let Ok(t) = chrono::DateTime::parse_from_rfc3339(&v.to_uppercase()) {
        return timed(t.timestamp());
    }
    for f in ["%Y-%m-%d %H:%M", "%Y-%m-%dt%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dt%H:%M:%S"] {
        if let Ok(d) = NaiveDateTime::parse_from_str(&v, f) {
            return timed(local_ts(d)?);
        }
    }
    let today = local(now).date_naive();
    let (word, rest) = v.split_once(' ').map_or((v.as_str(), ""), |(w, r)| (w, r));
    let named = match word {
        "today" => Some(today),
        "tomorrow" => Some(today + chrono::Days::new(1)),
        _ => None,
    };
    if let Some(d) = named {
        return match rest.trim() {
            "" => Ok(Some((d.format("%Y-%m-%d").to_string(), None))),
            t => timed(local_ts(d.and_time(time_of(t).ok_or_else(bad)?))?),
        };
    }
    let (n, unit) = v.split_at(v.len().saturating_sub(1));
    let n = n.parse::<i64>().ok().filter(|n| *n >= 0).ok_or_else(bad)?;
    match unit {
        "d" | "w" => {
            let days = if unit == "w" { n * 7 } else { n };
            Ok(Some(((today + chrono::Days::new(days as u64)).format("%Y-%m-%d").to_string(), None)))
        }
        "m" => timed(now + n * 60),
        "h" => timed(now + n * 3600),
        _ => Err(bad()),
    }
}

/// Seconds as whole minutes, rounded up, at least 1.
fn minutes(secs: i64) -> i64 {
    ((secs + 59) / 60).max(1)
}

/// How a todo's due time reads at `now`: "today, all day", "2026-12-20, all day, overdue", "today at 14:00, in
/// 12 min", "at 09:00, 2 h overdue".
pub fn due_label(t: &Todo, now: i64) -> Option<String> {
    let d = t.due.as_deref()?;
    let today = today_of(now);
    let when = |date: &str| if date == today { "today".to_string() } else { date.to_string() };
    Some(match t.due_at {
        None if d < today.as_str() => format!("{d}, all day, overdue"),
        None => format!("{}, all day", when(d)),
        Some(at) => {
            let hm = local(at).format("%H:%M");
            let gap = (at - now).abs();
            let span = if gap < 3600 { format!("{} min", minutes(gap)) } else if gap < 86400 { format!("{} h", gap / 3600) } else { format!("{} d", gap / 86400) };
            if at > now { format!("{} at {hm}, in {span}", when(&day(at))) } else { format!("{} at {hm}, {span} overdue", when(&day(at))) }
        }
    })
}

/// The thought a todo belongs to now: thought ids change when thoughts join, so the session finds it first.
fn thought_now(ix: &Index, t: &Todo) -> Option<String> {
    t.session.as_deref().and_then(|sid| ix.session_thought(&format!("claude:{sid}")))
        .or_else(|| t.thought.clone().filter(|id| ix.thought(id).is_some()))
}

fn thought_of(ix: Option<&Index>, t: &Todo) -> Option<String> {
    match ix {
        Some(ix) => thought_now(ix, t),
        None => t.thought.clone(),
    }
}

fn id_of(v: &str) -> Result<i64, String> {
    v.trim().trim_start_matches('t').parse::<i64>().map_err(|_| format!("id is a todo id such as t12, not {v:?}"))
}

/// `todo` with action add: store one item with the caller's thought and session. Returns {id, thought, session, due}.
pub fn add(db: &Db, ix: &Index, a: &Map<String, Value>, c: &Caller) -> Result<Value, String> {
    let text = one_line(&s(a, "text"));
    if text.is_empty() {
        return Err("add needs text: what to follow up on".into());
    }
    if text.chars().count() > TEXT {
        return Err(format!("text has {} characters; at most {TEXT}", text.chars().count()));
    }
    let now = store::now() as i64;
    let (due, due_at) = due_of(&s(a, "due"), now)?.map_or((None, None), |(d, at)| (Some(d), at));
    let session = memstore::tool_caller(db, ix, c.session, c.conn, c.cwd, &text).map(|f| f.0);
    let thought_arg = s(a, "thought");
    let thought = if thought_arg.is_empty() {
        session.as_deref().and_then(|s| ix.session_thought(&format!("claude:{s}")))
    } else {
        let t = match index::thoughts::link(&thought_arg) {
            Some(Link::Thought(t)) => t,
            Some(Link::Session(sid)) => ix.session_thought(&sid).ok_or_else(|| format!("no thought holds session {sid}"))?,
            None => thought_arg.clone(),
        };
        if ix.thought(&t).is_none() {
            return Err(format!("no thought {t}: pass a thought id (th_...) from the thoughts tool"));
        }
        Some(t)
    };
    let cwd = (!c.cwd.is_empty()).then(|| c.cwd.to_string());
    let branch = cwd.as_deref().and_then(|p| family::branch(Path::new(p)));
    let id = db.tx(|t| {
        t.execute("INSERT INTO todo (at, text, due, due_at, session_id, thought_id, cwd, branch) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                  params![now, text, due, due_at, session, thought, cwd, branch])?;
        Ok(t.last_insert_rowid())
    }).map_err(|e| format!("the todo was not stored: {e}"))?;
    crate::usage::note_session(session.clone());
    let todo = Todo { due: due.clone(), due_at, ..Default::default() };
    let mut out = json!({"id": format!("t{id}"), "text": text, "due": due_label(&todo, now), "all_day": due.is_some() && due_at.is_none(),
                         "thought": thought, "session": session});
    if thought.is_none() && session.is_none() {
        out["note"] = json!("pond could not tell your session or thought: the todo has no link. Pass thought or session to tag it.");
    }
    Ok(out)
}

/// `todo` with action done or drop: close one open item. Returns {id, status}.
pub fn close(db: &Db, ix: &Index, a: &Map<String, Value>, c: &Caller, status: &str) -> Result<Value, String> {
    let id = id_of(&s(a, "id"))?;
    let reason = one_line(&s(a, "reason"));
    if reason.chars().count() > TEXT {
        return Err(format!("reason has {} characters; at most {TEXT}", reason.chars().count()));
    }
    let now = store::now() as i64;
    let have: Option<String> = db.read(|c| c.query_row("SELECT status FROM todo WHERE id = ?", [id], |r| r.get(0)).optional())
        .map_err(|e| e.to_string())?;
    match have.as_deref() {
        None => return Err(format!("no todo t{id}")),
        Some("open") => {}
        Some(x) => return Err(format!("todo t{id} is already {x}")),
    }
    let session = memstore::tool_caller(db, ix, c.session, c.conn, c.cwd, &format!("t{id}")).map(|f| f.0);
    db.tx(|t| t.execute("UPDATE todo SET status = ?1, closed_at = ?2, closed_session = ?3, reason = ?4 WHERE id = ?5",
                        params![status, now, session, (!reason.is_empty()).then_some(&reason), id]))
        .map_err(|e| format!("the todo was not changed: {e}"))?;
    Ok(json!({"id": format!("t{id}"), "status": status}))
}

/// Due ones first, by day and then time (an all-day todo before the timed ones of its day); then the rest, oldest
/// first; with `all`, the closed ones last.
const ORDER: &str = "ORDER BY status != 'open', due IS NULL, due, COALESCE(due_at, 0), at, id";

pub fn rows(db: &Db, all: bool, limit: usize) -> Vec<Todo> {
    let filter = if all { "" } else { "WHERE status = 'open'" };
    let sql = format!("SELECT {COLS} FROM todo {filter} {ORDER} LIMIT {limit}");
    db.read(|c| c.prepare(&sql)?.query_map([], row)?.collect()).unwrap_or_default()
}

/// `todo` with action list: the queue as text, two lines for each item, with the links that open its work.
pub fn list(db: &Db, ix: &Index, a: &Map<String, Value>) -> String {
    let all = a.get("all").and_then(Value::as_bool).unwrap_or(false);
    let items = rows(db, all, LIST);
    if items.is_empty() {
        return if all { "No todos.".into() } else { "No open todos.".into() };
    }
    let now = store::now() as i64;
    let home = ix.config().home.to_string_lossy().into_owned();
    let open = items.iter().filter(|t| t.status == "open").count();
    let mut out = format!("{open} open todo{}{}:\n", if open == 1 { "" } else { "s" },
                          if all { ", then the closed ones" } else { ", due first" });
    for t in &items {
        let mut head = format!("- t{} {}", t.id, t.text);
        if t.status == "open" && let Some(l) = due_label(t, now) {
            head.push_str(&format!(" (due {l})"));
        }
        if t.status != "open" {
            let why = t.reason.as_deref().map(|r| format!(": {r}")).unwrap_or_default();
            head.push_str(&format!(" [{} {}{why}]", t.status, t.closed_at.map(day).unwrap_or_default()));
        }
        let mut tags = vec![format!("added {}", day(t.at))];
        if let Some(th) = thought_now(ix, t) {
            let name = ix.thought(&th).and_then(|v| v["name"].as_str().map(String::from)).unwrap_or_default();
            tags.push(if name.is_empty() { format!("pond://thought/{th}") } else { format!("\"{name}\" pond://thought/{th}") });
        }
        if let Some(sid) = &t.session {
            tags.push(format!("pond://session/claude:{sid}"));
        }
        if let Some(c) = &t.cwd {
            tags.push(c.strip_prefix(&home).map(|r| format!("~{r}")).unwrap_or_else(|| c.clone()));
        }
        out.push_str(&format!("{head}\n  {}\n", tags.join(" · ")));
    }
    out.push_str("\nrecall a pond:// link for the work behind an item. Close one with action done or drop and its id.\n");
    out
}

/// The open todos that are due at `now`: an all-day todo from the start of its day, a timed one LEAD_SECONDS before
/// its time.
pub fn due(db: &Db, now: i64) -> Vec<Todo> {
    let sql = format!("SELECT {COLS} FROM todo WHERE status = 'open' AND due IS NOT NULL \
                       AND ((due_at IS NULL AND due <= ?1) OR due_at <= ?2) {ORDER}");
    db.read(|c| c.prepare(&sql)?.query_map(params![today_of(now), now + LEAD_SECONDS], row)?.collect()).unwrap_or_default()
}

/// A card of the due todos that `session` has no `todo_seen` row for today, with their ids. The card does not
/// filter by repo. None: no such todo.
pub fn due_card(db: &Db, ix: Option<&Index>, session: &str, now: i64) -> Option<(String, Vec<i64>)> {
    let today = today_of(now);
    let seen: Vec<i64> = db.read(|c| c.prepare("SELECT todo_id FROM todo_seen WHERE session_id = ? AND day = ?")?
        .query_map([session, today.as_str()], |r| r.get(0))?.collect()).unwrap_or_default();
    let items: Vec<Todo> = due(db, now).into_iter().filter(|t| !seen.contains(&t.id)).collect();
    if items.is_empty() {
        return None;
    }
    let mut text = String::from("pond todos that are due (the user's follow-ups; tell the user about them, with the time):\n");
    for t in items.iter().take(CARD_ITEMS) {
        text.push_str(&format!("- t{} {} (due {})", t.id, t.text, due_label(t, now).unwrap_or_default()));
        if let Some(th) = thought_of(ix, t) {
            text.push_str(&format!(" · pond://thought/{th}"));
        }
        text.push('\n');
    }
    if items.len() > CARD_ITEMS {
        text.push_str(&format!("…and {} more.\n", items.len() - CARD_ITEMS));
    }
    text.push_str("Call the pond todo tool to see the queue. Close an item with action done or drop.");
    Some((text, items.iter().map(|t| t.id).collect()))
}

/// Add a `todo_seen` row for each id for the day of `now`, and remove rows older than 7 days.
pub fn mark_seen(db: &Db, session: &str, ids: &[i64], now: i64) -> bool {
    let today = today_of(now);
    db.tx(|t| {
        for id in ids {
            t.execute("INSERT OR IGNORE INTO todo_seen (session_id, todo_id, day) VALUES (?1, ?2, ?3)", params![session, id, today])?;
        }
        t.execute("DELETE FROM todo_seen WHERE day < date(?1, '-7 days')", [&today])?;
        Ok(())
    }).is_ok()
}

/// True when a notification for `t` can show at `now`: a timed todo from LEAD_SECONDS before its time, an all-day
/// todo from ALL_DAY_NOTIFY_HOUR of its day, or at once on a later day.
fn notify_now(t: &Todo, now: i64) -> bool {
    match (t.due_at, t.due.as_deref()) {
        (Some(at), _) => at - LEAD_SECONDS <= now,
        (None, Some(d)) => {
            let today = today_of(now);
            d < today.as_str() || (d == today && local(now).time() >= NaiveTime::from_hms_opt(ALL_DAY_NOTIFY_HOUR, 0, 0).unwrap_or_default())
        }
        (None, None) => false,
    }
}

/// The due todos with no `notified_at` that can show at `now`: id, text, title, all_day, overdue, and the thought
/// with its name.
pub fn due_unnotified(db: &Db, ix: Option<&Index>, now: i64) -> Value {
    due_items(db, ix, now, true)
}

/// Every todo that is due at `now`, notified or not, in the form of `due_unnotified`.
pub fn due_all(db: &Db, ix: Option<&Index>, now: i64) -> Value {
    due_items(db, ix, now, false)
}

fn due_items(db: &Db, ix: Option<&Index>, now: i64, unnotified: bool) -> Value {
    let items: Vec<Value> = due(db, now).into_iter().filter(|t| !unnotified || (notify_now(t, now) && !notified(db, t.id))).map(|t| {
        let thought = thought_of(ix, &t);
        let name = thought.as_deref().and_then(|th| ix?.thought(th)).and_then(|v| v["name"].as_str().map(String::from));
        let overdue = match t.due_at {
            Some(at) => at <= now,
            None => t.due.as_deref() < Some(today_of(now).as_str()),
        };
        let lead = match (t.due_at, overdue) {
            (None, true) => "Overdue (all day)".to_string(),
            (None, false) => "Today (all day)".to_string(),
            (Some(at), true) => format!("Overdue since {}", local(at).format("%H:%M")),
            (Some(at), false) => format!("At {} (in {} min)", local(at).format("%H:%M"), minutes(at - now)),
        };
        json!({"id": format!("t{}", t.id), "text": t.text, "title": format!("{lead}: {}", t.text), "due": due_label(&t, now),
               "all_day": t.due_at.is_none(), "overdue": overdue, "thought": thought, "thought_name": name})
    }).collect();
    json!({"todos": items})
}

fn notified(db: &Db, id: i64) -> bool {
    db.read(|c| c.query_row("SELECT notified_at IS NOT NULL FROM todo WHERE id = ?", [id], |r| r.get(0))).unwrap_or(true)
}

/// Set `notified_at` on the todos that have none. Ids are `t12` or `12`. Returns how many changed.
pub fn mark_notified(db: &Db, ids: &[String], now: i64) -> usize {
    let ids: Vec<i64> = ids.iter().filter_map(|i| id_of(i).ok()).collect();
    db.tx(|t| {
        let mut n = 0;
        for id in &ids {
            n += t.execute("UPDATE todo SET notified_at = ?1 WHERE id = ?2 AND notified_at IS NULL", params![now, id])?;
        }
        Ok(n)
    }).unwrap_or(0)
}

pub fn todo_in(db: &Db, ix: &Index, a: &Map<String, Value>, c: &Caller) -> Result<Value, String> {
    match s(a, "action").to_lowercase().as_str() {
        "" | "list" => Ok(Value::String(list(db, ix, a))),
        "add" => add(db, ix, a, c),
        "done" => close(db, ix, a, c, "done"),
        "drop" | "dropped" => close(db, ix, a, c, "dropped"),
        x => Err(format!("action is add, list, done or drop, not {x:?}")),
    }
}

pub fn mcp_todo(e: &crate::engine::Engine, a: &Map<String, Value>, conn: &crate::mcp::Conn) -> Result<Value, String> {
    let db = memstore::db().ok_or("the memory store (store.db) did not open")?;
    let c = Caller { cwd: &conn.cwd, conn: &conn.id, session: a.get("session").and_then(Value::as_str).filter(|s| !s.trim().is_empty()) };
    todo_in(db, &e.ix, a, &c)
}

#[cfg(test)]
mod tests;
