//! Decision records: who decided what, why, and with which evidence.
//!
//! pond has no text model, so it cannot read a reason out of free text. The agent that makes a decision writes the
//! reason and the evidence as fields, and pond refuses a decision with no reason. A record names a person (the
//! author), the agent tool and the session, so that another agent can say to its user who decided what and why.
//!
//! The records are in the table `decisions` of store.db. That file holds what cannot be made again: a message of
//! the bus is gone after 7 days, and a decision must stay. `pond export` writes one line for each record.
//!
//! This module has no model and no network. It matches a record to a topic by shared words, as the message bus did
//! for its `decision` messages.

use std::collections::HashSet;
use std::path::Path;

use serde::{Deserialize, Serialize};
use store::Db;
use store::rusqlite::{self, Connection, OpenFlags, params};

use crate::memory;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS decisions (
  id        TEXT PRIMARY KEY,
  at        INTEGER NOT NULL,
  author    TEXT NOT NULL,
  client    TEXT,
  session   TEXT,
  repo      TEXT,
  cwd       TEXT,
  branch    TEXT,
  what      TEXT NOT NULL,
  why       TEXT NOT NULL CHECK (length(trim(why)) > 0),
  evidence  TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(evidence)),
  rejected  TEXT,
  bus_id    INTEGER
) STRICT;
CREATE INDEX IF NOT EXISTS decisions_at ON decisions (at);";

pub const WHAT_CHARS: usize = 600;
pub const WHY_CHARS: usize = 600;
pub const REJECTED_CHARS: usize = 300;
pub const LINKS: usize = 8;
pub const LINK_CHARS: usize = 300;
const AUTHOR_CHARS: usize = 80;
/// The card of the prompt hook cuts the fields, because Claude Code drops a hook answer of 10,000 bytes or more.
const CARD_WHAT: usize = 200;
const CARD_WHY: usize = 240;
const CARD_REJECTED: usize = 120;
const CARD_LINKS: usize = 3;
const STEM: usize = 4;

/// The refusal of a decision with no reason. It says what the agent must add.
pub const NO_WHY: &str = "A decision needs why: the reason, in one or two sentences. pond has no text model, so it cannot read \
the reason from text. Call post again with kind decision, the same text, and why. Add evidence too: a list of links that show \
the reason (a pond://session/ link, a pull request, a ticket, or a file path with its line). Add rejected when you chose \
against an option. Nothing was stored.";

/// The last line of an answer that shows decisions. It keeps an agent from the two wrong reactions: to go against
/// a decision in silence, and to obey it without the user.
pub const ADVICE: &str = "If one of these decisions conflicts with the current task, tell the user before you continue: name the \
person, the date, the decision and the reason, and give the evidence link. Offer to ask that person (post with kind question). \
Do not go against the decision in silence. Do not obey it without the user: the user decides.";

/// One decision. `team` and `bus_id` are not part of the record as it is exported.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decision {
    pub id: String,
    /// Seconds since 1970.
    pub at: i64,
    /// The name of the person whose agent session made the decision.
    pub author: String,
    /// The agent tool, as it names itself to pond as an MCP client.
    pub client: Option<String>,
    pub session: Option<String>,
    /// The family key of the repo (see `family`).
    pub repo: Option<String>,
    pub cwd: Option<String>,
    pub branch: Option<String>,
    pub what: String,
    pub why: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub rejected: Option<String>,
    /// The record came from the team server, not from this Mac.
    #[serde(skip)]
    pub team: bool,
    /// The message of the bus that told the live sessions about the decision.
    #[serde(skip)]
    pub bus_id: Option<i64>,
}

/// The fields that an agent gives, and what pond knows about the caller.
#[derive(Debug, Clone, Default)]
pub struct New<'a> {
    pub author: &'a str,
    pub client: &'a str,
    pub session: Option<&'a str>,
    pub repo: Option<&'a str>,
    pub cwd: &'a str,
    pub branch: Option<&'a str>,
    pub what: &'a str,
    pub why: &'a str,
    pub evidence: Vec<String>,
    pub rejected: &'a str,
}

fn one_line(s: &str) -> String {
    let kept: String = s.chars().filter(|c| c.is_whitespace() || !c.is_control()).collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        return s.to_string();
    }
    format!("{}…", s.chars().take(n.saturating_sub(1)).collect::<String>().trim_end())
}

fn some(s: &str) -> Option<String> {
    Some(one_line(s)).filter(|v| !v.is_empty())
}

/// The record of `n` at the time `now`, or the text that tells the agent what to change. Nothing is stored.
pub fn check(n: &New, now: i64) -> Result<Decision, String> {
    let what = one_line(n.what);
    let why = one_line(n.why);
    if what.is_empty() {
        return Err("give text: the decision, in one sentence".into());
    }
    if why.is_empty() {
        return Err(NO_WHY.into());
    }
    for (name, value, most) in [("text", &what, WHAT_CHARS), ("why", &why, WHY_CHARS)] {
        let len = value.chars().count();
        if len > most {
            return Err(format!("{name} has {len} characters; at most {most}. Write it shorter."));
        }
    }
    let rejected = some(n.rejected);
    if rejected.as_ref().is_some_and(|r| r.chars().count() > REJECTED_CHARS) {
        return Err(format!("rejected has at most {REJECTED_CHARS} characters. Write it shorter."));
    }
    let evidence: Vec<String> = n.evidence.iter().map(|l| one_line(l)).filter(|l| !l.is_empty()).collect();
    if evidence.len() > LINKS || evidence.iter().any(|l| l.chars().count() > LINK_CHARS) {
        return Err(format!("evidence has at most {LINKS} links of at most {LINK_CHARS} characters"));
    }
    let author: String = one_line(n.author).chars().take(AUTHOR_CHARS).collect();
    if author.is_empty() {
        return Err("pond does not know the name of the author: set the setting author".into());
    }
    let session = n.session.and_then(some);
    let key = format!("{now}\n{author}\n{}\n{what}", session.as_deref().unwrap_or(""));
    Ok(Decision {
        id: format!("d_{}", &memory::sha256_hex(key.as_bytes())[..10]),
        at: now, author, client: some(n.client), session, repo: n.repo.and_then(some), cwd: some(n.cwd),
        branch: n.branch.and_then(some), what, why, evidence, rejected, team: false, bus_id: None,
    })
}

/// Store a record. A record with the same id is there already: then nothing changes.
pub fn add(db: &Db, d: &Decision) -> rusqlite::Result<usize> {
    db.tx(|t| t.execute(
        "INSERT OR IGNORE INTO decisions (id, at, author, client, session, repo, cwd, branch, what, why, evidence, rejected, bus_id) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
        params![d.id, d.at, d.author, d.client, d.session, d.repo, d.cwd, d.branch, d.what, d.why,
                serde_json::json!(d.evidence).to_string(), d.rejected, d.bus_id]))
}

pub fn set_bus_id(db: &Db, id: &str, bus_id: i64) -> rusqlite::Result<usize> {
    db.tx(|t| t.execute("UPDATE decisions SET bus_id = ?1 WHERE id = ?2", params![bus_id, id]))
}

fn rows(c: &Connection) -> rusqlite::Result<Vec<Decision>> {
    c.prepare("SELECT id, at, author, client, session, repo, cwd, branch, what, why, evidence, rejected, bus_id FROM decisions \
               ORDER BY at DESC, id")?
        .query_map([], |r| {
            let evidence: String = r.get(10)?;
            Ok(Decision {
                id: r.get(0)?, at: r.get(1)?, author: r.get(2)?, client: r.get(3)?, session: r.get(4)?, repo: r.get(5)?,
                cwd: r.get(6)?, branch: r.get(7)?, what: r.get(8)?, why: r.get(9)?,
                evidence: serde_json::from_str(&evidence).unwrap_or_default(), rejected: r.get(11)?, team: false, bus_id: r.get(12)?,
            })
        })?.collect()
}

/// All the records, the newest first.
pub fn list(db: &Db) -> Vec<Decision> {
    db.read(rows).unwrap_or_default()
}

/// The records of store.db in the data folder `data`, read only. A data folder with no store, or a store from
/// before this table, has no records.
pub fn read_store(data: &Path) -> Result<Vec<Decision>, String> {
    let p = data.join("store.db");
    if !p.is_file() {
        return Ok(Vec::new());
    }
    let c = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("{}: {e}", p.display()))?;
    c.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    let has = c.prepare("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'decisions'").and_then(|mut s| s.exists([]))
        .map_err(|e| format!("{}: {e}", p.display()))?;
    if !has {
        return Ok(Vec::new());
    }
    rows(&c).map_err(|e| format!("{}: {e}", p.display()))
}

/// Two words are the same word when they are equal, or when they start with the same 4 letters or more and differ
/// only after the last letter of the shorter one ("retry" and "retries").
pub fn same_word(a: &str, b: &str) -> bool {
    let shared = a.chars().zip(b.chars()).take_while(|(x, y)| x == y).count();
    let short = a.chars().count().min(b.chars().count());
    a == b || shared >= STEM.max(short.saturating_sub(1))
}

/// How many of `words` the text holds.
pub fn shared(words: &HashSet<String>, text: &str) -> usize {
    let theirs = memory::content_words(text);
    words.iter().filter(|w| theirs.iter().any(|t| same_word(w, t))).count()
}

fn sentence(s: &str) -> &str {
    s.trim().trim_end_matches(['.', '!', ';'])
}

impl Decision {
    pub fn day(&self) -> String {
        chrono::DateTime::from_timestamp(self.at, 0).map(|d| d.format("%Y-%m-%d").to_string()).unwrap_or_default()
    }

    /// All the text of the record, for a match to the topic of the `decisions` tool.
    pub fn topic_text(&self) -> String {
        format!("{} {} {} {}", self.what, self.why, self.rejected.as_deref().unwrap_or(""), self.evidence.join(" "))
    }

    /// What the decision is about, for a match to a prompt. The reason is left out: its words say why, not what,
    /// and a prompt that shares only those is about another subject.
    pub fn task_text(&self) -> String {
        format!("{} {}", self.what, self.rejected.as_deref().unwrap_or(""))
    }

    /// The record as one block that an agent can repeat to its user almost word for word:
    /// `<who> decided on <date>: <what>. Why: <why>. Rejected: <option>. Evidence: <links>`, then a line that
    /// says where the record comes from. No full stop follows the links, because it would become part of the last
    /// link. `card`: the fields are cut for the prompt hook.
    pub fn block(&self, who: &str, card: bool) -> String {
        let fit = |s: &str, n: usize| if card { cut(s, n) } else { s.to_string() };
        let mut out = format!("- {who} decided on {}: {}. Why: {}.", self.day(), fit(sentence(&self.what), CARD_WHAT), fit(sentence(&self.why), CARD_WHY));
        if let Some(r) = &self.rejected {
            out.push_str(&format!(" Rejected: {}.", fit(sentence(r), CARD_REJECTED)));
        }
        let most = if card { CARD_LINKS } else { LINKS };
        let mut links: Vec<String> = self.evidence.iter().take(most).cloned().collect();
        if links.len() < self.evidence.len() {
            links.push(format!("+{} more", self.evidence.len() - links.len()));
        }
        out.push_str(&if links.is_empty() { " Evidence: none given.".to_string() } else { format!(" Evidence: {}", links.join(", ")) });
        let mut from = vec![self.id.clone()];
        if self.team {
            from.push("from the team server".into());
        }
        if let Some(s) = &self.session {
            let id: String = s.rsplit(':').next().unwrap_or(s).chars().take(8).collect();
            from.push(format!("{} session {id}", self.client.as_deref().unwrap_or("agent")));
        } else if let Some(c) = &self.client {
            from.push(c.clone());
        }
        if let Some(b) = &self.branch {
            from.push(format!("branch {b}"));
        }
        out.push_str(&format!("\n  [{}]", from.join("; ")));
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn new<'a>(what: &'a str, why: &'a str) -> New<'a> {
        New {
            author: "Ana Ito", client: "claude-code", session: Some("11112222-aaaa"), repo: Some("github.com/acme/app"), cwd: "/w/app",
            branch: Some("main"), what, why, evidence: vec!["pond://session/claude:11112222-aaaa#3".into(), "src/queue.rs:40".into()],
            rejected: "a retry queue in the worker",
        }
    }

    #[test]
    fn a_decision_without_why_is_refused_and_the_text_says_what_to_add() {
        let e = check(&new("do not add a retry queue", "  "), 100).unwrap_err();
        assert_eq!(e, NO_WHY);
        for word in ["why", "evidence", "rejected", "Nothing was stored"] {
            assert!(e.contains(word), "{word}");
        }
        assert!(check(&new("", "a reason"), 100).unwrap_err().contains("give text"));
        let long = "x".repeat(WHY_CHARS + 1);
        assert!(check(&new("do it", &long), 100).unwrap_err().contains("why has 601 characters"));
        let mut many = new("do it", "a reason");
        many.evidence = vec!["a".into(); LINKS + 1];
        assert!(check(&many, 100).unwrap_err().contains("at most 8 links"));
        let anonymous = New { author: " ", ..new("do it", "a reason") };
        assert!(check(&anonymous, 100).unwrap_err().contains("setting author"));
    }

    #[test]
    fn a_record_round_trips_through_the_store() {
        let db = Db::memory(SCHEMA).unwrap();
        let d = check(&new("Do not add a retry queue.", "The sender retries already;\n a second queue sends duplicates."), 1_797_000_000).unwrap();
        assert!(d.id.starts_with("d_") && d.id.len() == 12, "{}", d.id);
        assert_eq!(d.why, "The sender retries already; a second queue sends duplicates.", "one line");
        assert_eq!(add(&db, &d).unwrap(), 1);
        assert_eq!(add(&db, &d).unwrap(), 0, "the same record is stored one time");
        set_bus_id(&db, &d.id, 7).unwrap();
        let got = list(&db);
        assert_eq!(got, vec![Decision { bus_id: Some(7), ..d.clone() }]);
        let bad = db.tx(|t| t.execute("INSERT INTO decisions (id, at, author, what, why) VALUES ('d_x', 1, 'Ana', 'x', ' ')", []));
        assert!(bad.is_err(), "the table also refuses an empty reason");
    }

    #[test]
    fn the_block_names_the_person_the_date_the_reason_and_the_evidence() {
        let d = check(&new("Do not add a retry queue.", "The sender retries already."), 1_797_000_000).unwrap();
        let id = &d.id;
        assert_eq!(d.block("Ana Ito", false), format!(
            "- Ana Ito decided on 2026-12-11: Do not add a retry queue. Why: The sender retries already. Rejected: a retry queue in the \
             worker. Evidence: pond://session/claude:11112222-aaaa#3, src/queue.rs:40\n  [{id}; claude-code session 11112222; branch main]"));
        let bare = Decision { evidence: Vec::new(), rejected: None, session: None, client: None, branch: None, team: true, ..d.clone() };
        assert_eq!(bare.block("Ben", false), format!(
            "- Ben decided on 2026-12-11: Do not add a retry queue. Why: The sender retries already. Evidence: none given.\n  \
             [{id}; from the team server]"));
        let long = Decision { why: "y".repeat(500), evidence: vec!["a".into(), "b".into(), "c".into(), "d".into()], ..d };
        let card = long.block("Ana Ito", true);
        assert!(card.contains(&format!("{}…", "y".repeat(CARD_WHY - 1))) && card.contains("Evidence: a, b, c, +1 more"), "{card}");
    }

    #[test]
    fn words_match_with_their_endings() {
        assert!(same_word("retry", "retries") && same_word("queue", "queues") && !same_word("pre", "prefer"));
        let words = memory::content_words("retry policy for the webhook queue");
        let d = check(&new("do not add a retry queue", "the sender retries already"), 1).unwrap();
        assert_eq!(shared(&words, &d.task_text()), 2);
        assert_eq!(shared(&words, "the login page"), 0);
    }

    #[test]
    fn a_data_folder_without_the_table_has_no_records() {
        let dir = std::env::temp_dir().join(format!("pond-decided-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(read_store(&dir), Ok(Vec::new()), "no store.db");
        let db = Db::open(&dir.join("store.db"), "CREATE TABLE IF NOT EXISTS other (k TEXT) STRICT", 1).unwrap();
        assert_eq!(read_store(&dir), Ok(Vec::new()), "a store from before the table");
        db.write().execute_batch(SCHEMA).unwrap();
        let d = check(&new("use one queue", "two queues send duplicates"), 5).unwrap();
        add(&db, &d).unwrap();
        assert_eq!(read_store(&dir), Ok(vec![d]));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
