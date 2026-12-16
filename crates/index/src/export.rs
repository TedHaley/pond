//! `pond export`, contract version 1: all local records as JSONL, with no filter.
//!
//! The export reads index.db and the artifact store. It reads only, and it sends nothing on the network. The file
//! is for a reader on this Mac: a sync client, or the user. That reader decides what leaves the Mac. Thus a line
//! holds the full text, absolute paths and the local session ids.
//!
//! Each line is one JSON object:
//! 1. The header: `{"type":"header","pond_export":1,"app","home","since"}`.
//! 2. One `"type":"thought"` line for each thought: its name and its parts. A part is the exchanges `a` to `z`
//!    of one session. These lines come before the session lines, so that a reader can map each exchange to its
//!    thought in one pass.
//! 3. One `"type":"session"` line for each exchange (a prompt and its reply). Its id is `<session>#<k>`.
//! 4. One `"type":"memory"` line for each memory chunk. Its id is `<memory>#<chunk>`.
//! 5. One `"type":"artifact"` line for the live version of each artifact.
//! 6. One `"type":"skill"` line for each of the user's own skills.
//! 7. One `"type":"decision"` line for each decision record of store.db: the author, the decision, the reason, the
//!    evidence links and the rejected option. A reader of version 1 that does not know the type skips the line.
//!
//! `rels` names the repo and the path of the working folder and of each touched file. `prs` and `tickets` are the
//! pull requests and tickets that the text names, at most 20 of each. A record with no vector or no time has
//! `null` there.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::Serialize;
use store::rusqlite::{self, Connection, OpenFlags};

use crate::{artifacts, decided, family, memory, skills, thoughts, vectors};

/// The version of the contract. It goes up when a reader of version 1 cannot read the new lines.
pub const VERSION: u32 = 1;
/// The dimension of an exported vector (EmbeddingGemma).
pub const DIM: usize = 768;
/// The maximum number of pull requests, and of tickets, that one record names.
const REFS_MAX: usize = 20;

/// A thing that a record relates to: a repo (its normalized remote, if it has one) and a path (a folder or a file).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Rel {
    pub repo: Option<String>,
    pub path: String,
}

/// A session line or a memory line.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Record {
    pub id: String,
    pub session: Option<String>,
    pub text: String,
    pub embedding: Option<Vec<f32>>,
    pub created_at: Option<String>,
    pub rels: Vec<Rel>,
    pub prs: Vec<String>,
    pub tickets: Vec<String>,
}

/// An artifact line: the live version of one artifact.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Artifact {
    pub id: String,
    pub title: String,
    pub version: u32,
    pub html: String,
    pub created_at: String,
    pub updated_at: String,
    pub session: Option<String>,
    pub rels: Vec<Rel>,
}

/// The exchanges `a` to `z` of one session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Part {
    pub session: String,
    pub a: i64,
    pub z: i64,
}

/// A thought line: one piece of work, which can have parts in more than one session.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Thought {
    pub id: String,
    pub name: String,
    pub started: Option<String>,
    pub updated: Option<String>,
    pub parts: Vec<Part>,
}

/// One line of the export. The `type` field comes first.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Line {
    Header { pond_export: u32, app: String, home: String, since: Option<String> },
    Thought(Thought),
    Session(Record),
    Memory(Record),
    Artifact(Artifact),
    Skill(Skill),
    Decision(Decision),
}

/// A decision line: one record of `decided`. `prs` and `tickets` are the ones that its text and its evidence name.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Decision {
    pub id: String,
    pub author: String,
    pub client: Option<String>,
    pub session: Option<String>,
    pub branch: Option<String>,
    pub what: String,
    pub why: String,
    pub evidence: Vec<String>,
    pub rejected: Option<String>,
    pub created_at: Option<String>,
    pub rels: Vec<Rel>,
    pub prs: Vec<String>,
    pub tickets: Vec<String>,
}

/// A skill line: one of the user's own skills, with the text of its files.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub description: String,
    pub updated_at: Option<String>,
    pub files: Vec<skills::File>,
    pub rels: Vec<Rel>,
}

/// The number of lines of each type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub thoughts: usize,
    pub sessions: usize,
    pub memories: usize,
    pub artifacts: usize,
    pub skills: usize,
    pub decisions: usize,
}

/// The options of a run.
#[derive(Debug, Clone, Default)]
pub struct Opts {
    pub since: Option<chrono::DateTime<chrono::Utc>>,
}

impl Opts {
    /// Whether `--since` leaves out a record of the time `t` (RFC 3339). A record with no time always goes out.
    fn too_old(&self, t: Option<&str>) -> bool {
        match (self.since, t.map(chrono::DateTime::parse_from_rfc3339)) {
            (Some(since), Some(Ok(d))) => d < since,
            _ => false,
        }
    }
}

fn utc(t: chrono::DateTime<chrono::Utc>) -> String {
    t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// The time `ts` as RFC 3339 in UTC, to the millisecond. None when it is not a time.
pub fn rfc3339(ts: &str) -> Option<String> {
    let t = ts.trim();
    let parsed = chrono::DateTime::parse_from_rfc3339(t).map(|d| d.with_timezone(&chrono::Utc)).ok().or_else(|| {
        chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f").or_else(|_| chrono::NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S%.f"))
            .ok().map(|n| n.and_utc())
    })?;
    Some(utc(parsed))
}

/// The vector of a blob (f16, little-endian, as `vectors::to_blob` writes it) as DIM f32 values. None when the
/// blob has another length or is all zeros.
pub fn vector(blob: Option<&[u8]>) -> Option<Vec<f32>> {
    let v = vectors::from_blob(blob?);
    (v.len() == DIM && v.iter().any(|x| *x != 0.0)).then_some(v)
}

/// The pull requests (`github.com/owner/name/pull/N`) and the ticket keys that a text names. A ticket key counts
/// when `user` wrote the text, or when the text has a link to the ticket.
pub fn refs(text: &str, user: bool, prs: &mut Vec<String>, tickets: &mut Vec<String>) {
    for c in thoughts::PULL.captures_iter(text) {
        let pr = format!("github.com/{}/pull/{}", c[1].to_lowercase(), &c[2]);
        if prs.len() < REFS_MAX && !prs.contains(&pr) {
            prs.push(pr);
        }
    }
    let mut add = |key: &str| {
        if tickets.len() < REFS_MAX && !tickets.iter().any(|t| t == key) {
            tickets.push(key.to_string());
        }
    };
    for c in thoughts::TICKET_URL.captures_iter(text) {
        add(&c[1]);
    }
    if user {
        for c in thoughts::TICKET.captures_iter(text) {
            if !thoughts::NOT_TICKETS.contains(&&c[1]) {
                add(&c[0]);
            }
        }
    }
}

type FindRepo<'a> = Box<dyn FnMut(&Path) -> Option<String> + 'a>;

/// The repo of a folder, cached per folder.
pub struct Repos<'a> {
    find: FindRepo<'a>,
    cache: HashMap<PathBuf, Option<String>>,
}

impl<'a> Repos<'a> {
    pub fn new(find: impl FnMut(&Path) -> Option<String> + 'a) -> Self {
        Repos { find: Box::new(find), cache: HashMap::new() }
    }

    /// The repos of the git checkouts on disk: their normalized `origin` URL.
    pub fn from_disk() -> Repos<'static> {
        Repos::new(family::remote_key)
    }

    pub fn of(&mut self, folder: &Path) -> Option<String> {
        if let Some(r) = self.cache.get(folder) {
            return r.clone();
        }
        let r = (self.find)(folder);
        self.cache.insert(folder.to_path_buf(), r.clone());
        r
    }
}

/// The working folder of a memory: its session's project, else the path its folder name decodes to.
fn memory_folder(id: &str, project: Option<String>) -> String {
    project.filter(|p| !p.is_empty())
        .or_else(|| memory::split_id(id).map(|(f, _)| crate::parsers::decode(f)))
        .unwrap_or_default()
}

/// The relations of a folder and of a list of files.
fn rels_of(repos: &mut Repos, folder: &str, files: &[String]) -> Vec<Rel> {
    let mut out: Vec<Rel> = Vec::new();
    if !folder.is_empty() {
        out.push(Rel { repo: repos.of(Path::new(folder)), path: folder.to_string() });
    }
    for f in files.iter().filter(|f| f.starts_with('/')) {
        let dir = Path::new(f).parent().unwrap_or(Path::new("/"));
        out.push(Rel { repo: repos.of(dir), path: f.clone() });
    }
    out
}

type Sink<'a> = dyn FnMut(&Line) -> Result<(), String> + 'a;
type ExRow = (String, i64, Option<String>, Option<String>, Option<String>, Option<String>, Option<Vec<u8>>, Option<String>, Option<String>);

/// Give `out` one line for each exchange and each memory chunk of the index on `c`.
pub fn run(c: &Connection, opts: &Opts, repos: &mut Repos, out: &mut Sink) -> Result<Counts, String> {
    let mut counts = Counts::default();
    let err = |e: rusqlite::Error| format!("index.db: {e}");

    // A thought goes out with all its parts, also the parts older than `--since`: a reader needs the full ranges
    // to map an exchange.
    let mut parts: HashMap<String, Vec<Part>> = HashMap::new();
    let mut st = c.prepare("SELECT thought_id, session_id, a, z FROM thought_parts ORDER BY started, session_id, a").map_err(err)?;
    // index.db keeps the end of a part exclusive. The contract gives the last exchange.
    let rows = st.query_map([], |r| Ok((r.get::<_, String>(0)?, Part { session: r.get(1)?, a: r.get(2)?, z: r.get::<_, i64>(3)? - 1 }))).map_err(err)?;
    for row in rows {
        let (id, part) = row.map_err(err)?;
        if part.z >= part.a {
            parts.entry(id).or_default().push(part);
        }
    }
    type ThoughtRow = (String, String, Option<String>, Option<String>);
    let mut st = c.prepare("SELECT id, COALESCE(name, auto_name, ''), started, updated FROM thoughts ORDER BY updated DESC, id").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(err)?;
    for row in rows {
        let (id, name, started, updated): ThoughtRow = row.map_err(err)?;
        let updated = updated.as_deref().and_then(rfc3339);
        let Some(parts) = parts.remove(&id) else { continue };
        if opts.too_old(updated.as_deref()) {
            continue;
        }
        out(&Line::Thought(Thought { id, name, started: started.as_deref().and_then(rfc3339), updated, parts }))?;
        counts.thoughts += 1;
    }

    // exchanges: the pull requests and tickets of each exchange are the ones that it names itself, so that a long
    // session does not put the refs of all its work on each record
    let mut st = c.prepare(
        "SELECT e.session_id, e.k, e.ts, e.prompt, e.reply, e.files, e.vec, s.project, COALESCE(s.updated, s.started) \
         FROM exchanges e LEFT JOIN sessions s ON s.id = e.session_id \
         WHERE e.session_id NOT LIKE 'claude:memory/%' ORDER BY e.session_id, e.k").map_err(err)?;
    let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?, r.get(7)?, r.get(8)?)))
        .map_err(err)?;
    for row in rows {
        let (sid, k, ts, prompt, reply, files, vec, project, updated): ExRow = row.map_err(err)?;
        let created_at = ts.filter(|t| !t.is_empty()).or(updated).as_deref().and_then(rfc3339);
        if opts.too_old(created_at.as_deref()) {
            continue;
        }
        let (prompt, reply) = (prompt.unwrap_or_default(), reply.unwrap_or_default());
        let (mut prs, mut tickets) = (Vec::new(), Vec::new());
        refs(&prompt, true, &mut prs, &mut tickets);
        refs(&reply, false, &mut prs, &mut tickets);
        let files: Vec<String> = serde_json::from_str(files.as_deref().unwrap_or("[]")).unwrap_or_default();
        out(&Line::Session(Record {
            id: format!("{sid}#{k}"),
            text: format!("{prompt}\n\n{reply}"),
            embedding: vector(vec.as_deref()),
            created_at,
            rels: rels_of(repos, project.as_deref().unwrap_or(""), &files),
            session: Some(sid),
            prs, tickets,
        }))?;
        counts.sessions += 1;
    }

    // memory chunks, one memory at a time: each chunk names the refs of the whole memory
    type MemRow = (String, i64, Option<String>, Option<Vec<u8>>, Option<String>, Option<String>);
    let mut st = c.prepare(
        "SELECT c.session_id, c.idx, c.text, c.vec, s.project, COALESCE(s.updated, s.started) \
         FROM chunks c LEFT JOIN sessions s ON s.id = c.session_id \
         WHERE c.session_id LIKE 'claude:memory/%' ORDER BY c.session_id, c.idx, c.id").map_err(err)?;
    let mem_rows: Vec<MemRow> = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))
        .map_err(err)?.collect::<rusqlite::Result<_>>().map_err(err)?;
    let mut i = 0;
    while i < mem_rows.len() {
        let id = mem_rows[i].0.clone();
        let j = mem_rows[i..].iter().position(|r| r.0 != id).map_or(mem_rows.len(), |n| i + n);
        let (mut prs, mut tickets) = (Vec::new(), Vec::new());
        for r in &mem_rows[i..j] {
            // the user's memory: a ticket key in it counts
            refs(r.2.as_deref().unwrap_or(""), true, &mut prs, &mut tickets);
        }
        let folder = memory_folder(&id, mem_rows[i].4.clone());
        let rels = rels_of(repos, &folder, &[]);
        for (_, idx, text, vec, _, updated) in &mem_rows[i..j] {
            let created_at = updated.as_deref().and_then(rfc3339);
            if opts.too_old(created_at.as_deref()) {
                continue;
            }
            out(&Line::Memory(Record {
                id: format!("{id}#{idx}"),
                session: None,
                text: text.clone().unwrap_or_default(),
                embedding: vector(vec.as_deref()),
                created_at,
                rels: rels.clone(),
                prs: prs.clone(),
                tickets: tickets.clone(),
            }))?;
            counts.memories += 1;
        }
        i = j;
    }
    Ok(counts)
}

/// Give `out` one line for the live version of each artifact of the data folder `data`, newest first. Ok is the
/// number of lines.
pub fn run_artifacts(data: &Path, opts: &Opts, repos: &mut Repos, out: &mut Sink) -> Result<usize, String> {
    let mut n = 0;
    for m in artifacts::list(data, None) {
        if opts.too_old(Some(&m.updated_at)) {
            continue;
        }
        let Some((m, version, html)) = artifacts::read(data, &m.id, None)? else { continue };
        let rels = rels_of(repos, &m.folder, &[]);
        out(&Line::Artifact(Artifact {
            id: m.id, title: m.title, version, html, created_at: m.created_at, updated_at: m.updated_at, session: m.session, rels,
        }))?;
        n += 1;
    }
    Ok(n)
}

/// Give `out` one line for each of the user's own skills below `home`. Ok is the number of lines. The folder of
/// a skill is its relation, so that a skill in a git checkout names its repo.
pub fn run_skills(home: &Path, opts: &Opts, repos: &mut Repos, out: &mut Sink) -> Result<usize, String> {
    let mut n = 0;
    for s in skills::list(home) {
        if opts.too_old(s.updated_at.as_deref()) {
            continue;
        }
        let rels = rels_of(repos, &s.path, &[]);
        out(&Line::Skill(Skill { id: s.id, name: s.name, description: s.description, updated_at: s.updated_at, files: s.files, rels }))?;
        n += 1;
    }
    Ok(n)
}

/// Give `out` one line for each decision record of the data folder `data`, newest first. Ok is the number of
/// lines.
pub fn run_decisions(data: &Path, opts: &Opts, repos: &mut Repos, out: &mut Sink) -> Result<usize, String> {
    let mut n = 0;
    for d in decided::read_store(data)? {
        let created_at = chrono::DateTime::from_timestamp(d.at, 0).map(utc);
        if opts.too_old(created_at.as_deref()) {
            continue;
        }
        let (mut prs, mut tickets) = (Vec::new(), Vec::new());
        // The agent wrote the record for the user, so a ticket key in it counts, as in a memory.
        refs(&d.topic_text(), true, &mut prs, &mut tickets);
        let rels = rels_of(repos, d.cwd.as_deref().unwrap_or(""), &[]);
        out(&Line::Decision(Decision {
            id: d.id, author: d.author, client: d.client, session: d.session, branch: d.branch, what: d.what, why: d.why,
            evidence: d.evidence, rejected: d.rejected, created_at, rels, prs, tickets,
        }))?;
        n += 1;
    }
    Ok(n)
}

/// The summary of an export, for stderr.
pub fn summary(c: &Counts) -> String {
    format!("exported {} thoughts, {} session lines, {} memory chunks, {} artifacts, {} skills, {} decisions",
            c.thoughts, c.sessions, c.memories, c.artifacts, c.skills, c.decisions)
}

/// A new file that only the user can read (mode 0600). A file that exists is made empty first.
fn private_file(p: &Path) -> std::io::Result<std::fs::File> {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    let f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(p)?;
    // `mode` applies only to a new file. A file that exists keeps its mode, so set it.
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    Ok(f)
}

/// Open index.db of the data folder `data` to read only.
pub fn open_index(data: &Path) -> Result<Connection, String> {
    let p = data.join("index.db");
    if !p.is_file() {
        return Err(format!("{} does not exist", p.display()));
    }
    let c = Connection::open_with_flags(&p, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)
        .map_err(|e| format!("{}: {e}", p.display()))?;
    c.busy_timeout(std::time::Duration::from_secs(10)).map_err(|e| e.to_string())?;
    Ok(c)
}

/// `pond export`: JSONL to `out` (a file, mode 0600) or to stdout. `app` is the version of pond. Ok is the summary
/// for stderr. A data folder with no index.db gives the header and the artifacts.
pub fn export(data: &Path, home: &Path, app: &str, opts: &Opts, out: Option<&Path>) -> Result<String, String> {
    let index = data.join("index.db").is_file().then(|| open_index(data)).transpose()?;
    let sink: Box<dyn Write> = match out {
        Some(p) => Box::new(private_file(p).map_err(|e| format!("write {}: {e}", p.display()))?),
        None => Box::new(std::io::stdout().lock()),
    };
    let mut w = std::io::BufWriter::new(sink);
    let mut put = |l: &Line| {
        serde_json::to_writer(&mut w, l).map_err(|e| e.to_string())?;
        w.write_all(b"\n").map_err(|e| e.to_string())
    };
    put(&Line::Header { pond_export: VERSION, app: app.to_string(), home: home.to_string_lossy().into_owned(), since: opts.since.map(utc) })?;
    let mut repos = Repos::from_disk();
    let mut counts = match &index {
        Some(c) => run(c, opts, &mut repos, &mut put)?,
        None => Counts::default(),
    };
    counts.artifacts = run_artifacts(data, opts, &mut repos, &mut put)?;
    counts.skills = run_skills(home, opts, &mut repos, &mut put)?;
    counts.decisions = run_decisions(data, opts, &mut repos, &mut put)?;
    w.flush().map_err(|e| e.to_string())?;
    let note = if index.is_none() { format!("\n{} does not exist: the export has no sessions and no memories", data.join("index.db").display()) } else { String::new() };
    Ok(format!("{}{note}", summary(&counts)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    #[test]
    fn remotes_normalize() {
        for u in ["git@github.com:Me/App.git", "https://github.com/Me/App", "https://user@github.com/Me/App.git",
                  "ssh://git@github.com:22/Me/App.git", "github.com/Me/App/"] {
            assert_eq!(family::normalize_url(u), "github.com/me/app", "{u}");
        }
    }

    #[test]
    fn times_are_rfc3339() {
        assert_eq!(rfc3339("2026-10-18T23:20:56.201Z").as_deref(), Some("2026-10-18T23:20:56.201Z"));
        assert_eq!(rfc3339("2026-07-04T21:40:45.939741+00:00").as_deref(), Some("2026-07-04T21:40:45.939Z"));
        assert_eq!(rfc3339("nope"), None);
    }

    fn vec_blob(x: f32) -> Vec<u8> {
        vectors::to_blob(&vec![x; DIM])
    }

    const LONG: usize = 40_000;

    /// An index with one session of two exchanges (the second has no vector and no time of its own), one session
    /// with no time at all, one older session, and two memories (one of two chunks).
    fn index() -> store::Db {
        let db = store::Db::memory(crate::db::SCHEMA).unwrap();
        db.tx(|t| {
            for (id, project, at) in [("claude:s1", "/w/app", Some("2026-12-02T10:00:00Z")), ("claude:s2", "/w/other", None),
                                      ("claude:s3", "/Users/me", Some("2026-11-01T10:00:00Z")),
                                      ("claude:memory/-w-app/rule", "/w/app", Some("2026-12-02T10:00:00Z")),
                                      ("claude:memory/-Users-me/home", "/Users/me", Some("2026-12-02T10:00:00Z"))] {
                t.execute("INSERT INTO sessions(id, project, started, updated) VALUES(?, ?, ?, ?)", rusqlite::params![id, project, at, at])?;
            }
            let ex = |sid: &str, k: i64, ts: Option<&str>, prompt: &str, reply: &str, files: &str, vec: Option<Vec<u8>>| {
                t.execute("INSERT INTO exchanges(session_id, k, ts, hash, prompt, reply, files, vec, branch) VALUES(?,?,?,?,?,?,?,?,?)",
                          rusqlite::params![sid, k, ts, "h", prompt, reply, files, vec, "feature/x"])
            };
            ex("claude:s1", 0, Some("2026-12-01T10:00:00.000Z"), "fix login for APP-7 and ABC-9 in /Users/me/w/app/a.rs",
               "see https://github.com/Me/App/pull/12 and https://github.com/you/other/pull/3", "[\"/w/app/a.rs\", \"/w/toy/b.rs\", \"rel.rs\"]",
               Some(vec_blob(0.5)))?;
            ex("claude:s1", 1, None, "and the tests", &"é".repeat(LONG), "[]", None)?;
            ex("claude:s2", 0, None, "other", "ok", "[]", Some(vec_blob(0.5)))?;
            ex("claude:s3", 0, Some("2026-11-01T10:00:00Z"), "old", "ok", "[]", Some(vec_blob(0.5)))?;
            for (idx, text) in [(0, "rule: use x for OPS-3"), (1, "see https://github.com/me/app/pull/4")] {
                t.execute("INSERT INTO chunks(session_id, idx, text, vec) VALUES('claude:memory/-w-app/rule', ?, ?, ?)",
                          rusqlite::params![idx, text, vec_blob(0.25)])?;
            }
            t.execute("INSERT INTO chunks(session_id, idx, text, vec) VALUES('claude:memory/-Users-me/home', 0, 'home: y', NULL)", [])?;
            Ok(())
        }).unwrap();
        db
    }

    fn fake_repos() -> Repos<'static> {
        Repos::new(|p: &Path| {
            let s = p.to_string_lossy();
            if s.starts_with("/w/app") { Some("github.com/me/app".into()) }
            else if s.starts_with("/w/toy") { Some("github.com/me/toy".into()) }
            else if s.starts_with("/w/other") { Some("github.com/you/other".into()) }
            else { None }
        })
    }

    /// Each line as it is in the file: written as JSON and read back.
    fn lines(db: &store::Db, opts: &Opts) -> (Vec<Value>, Counts) {
        let mut got: Vec<Value> = Vec::new();
        let counts = db.read(|c| Ok(run(c, opts, &mut fake_repos(), &mut |l| {
            got.push(serde_json::from_str(&serde_json::to_string(l).unwrap()).unwrap());
            Ok(())
        }))).unwrap().unwrap();
        (got, counts)
    }

    fn keys(v: &Value) -> Vec<&str> {
        v.as_object().unwrap().keys().map(String::as_str).collect()
    }

    const RECORD_KEYS: [&str; 9] = ["type", "id", "session", "text", "embedding", "created_at", "rels", "prs", "tickets"];

    #[test]
    fn a_run_writes_every_record_in_the_shape_of_the_contract() {
        let (got, counts) = lines(&index(), &Opts::default());
        assert_eq!(counts, Counts { thoughts: 0, sessions: 4, memories: 3, ..Default::default() });
        let ids: Vec<&str> = got.iter().map(|v| v["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["claude:s1#0", "claude:s1#1", "claude:s2#0", "claude:s3#0",
                         "claude:memory/-Users-me/home#0", "claude:memory/-w-app/rule#0", "claude:memory/-w-app/rule#1"]);

        let v = &got[0];
        assert_eq!(keys(v), RECORD_KEYS);
        assert_eq!((&v["type"], &v["session"]), (&json!("session"), &json!("claude:s1")));
        assert_eq!(v["text"], "fix login for APP-7 and ABC-9 in /Users/me/w/app/a.rs\n\nsee https://github.com/Me/App/pull/12 and https://github.com/you/other/pull/3",
                   "the text keeps its absolute paths");
        assert_eq!(v["embedding"].as_array().unwrap().len(), DIM);
        assert_eq!(v["embedding"][0], 0.5);
        assert_eq!(v["created_at"], "2026-12-01T10:00:00.000Z");
        assert_eq!(v["rels"], json!([
            {"repo": "github.com/me/app", "path": "/w/app"},
            {"repo": "github.com/me/app", "path": "/w/app/a.rs"},
            {"repo": "github.com/me/toy", "path": "/w/toy/b.rs"},
        ]), "the working folder, then each touched file with an absolute path");
        assert_eq!(v["prs"], json!(["github.com/me/app/pull/12", "github.com/you/other/pull/3"]));
        assert_eq!(v["tickets"], json!(["APP-7", "ABC-9"]), "no rule filters the tickets");

        // no vector: null. No time of its own: the time of its session. The text is not capped.
        let long = &got[1];
        assert_eq!(long["embedding"], Value::Null);
        assert_eq!(long["created_at"], "2026-12-02T10:00:00.000Z");
        assert_eq!(long["text"].as_str().unwrap().len(), "and the tests\n\n".len() + 2 * LONG);
        assert_eq!((&long["prs"], &long["tickets"]), (&json!([]), &json!([])));

        // no time at all: the record still goes out
        let s2 = &got[2];
        assert_eq!((&s2["created_at"], &s2["rels"]), (&Value::Null, &json!([{"repo": "github.com/you/other", "path": "/w/other"}])));
        assert_eq!(got[3]["rels"], json!([{"repo": null, "path": "/Users/me"}]), "a folder in no repo has a null repo");

        let home = &got[4];
        assert_eq!(keys(home), RECORD_KEYS);
        assert_eq!((&home["type"], &home["session"], &home["text"], &home["embedding"]), (&json!("memory"), &Value::Null, &json!("home: y"), &Value::Null));
        assert_eq!(home["rels"], json!([{"repo": null, "path": "/Users/me"}]));
        let rule = &got[6];
        assert_eq!(rule["text"], "see https://github.com/me/app/pull/4");
        assert_eq!(rule["embedding"][0], 0.25);
        assert_eq!(rule["created_at"], "2026-12-02T10:00:00.000Z");
        assert_eq!(rule["rels"], json!([{"repo": "github.com/me/app", "path": "/w/app"}]));
        assert_eq!((&rule["prs"], &rule["tickets"]), (&json!(["github.com/me/app/pull/4"]), &json!(["OPS-3"])), "the refs of the whole memory");
    }

    #[test]
    fn since_leaves_out_older_records_but_not_records_with_no_time() {
        let since = |t: &str| Opts { since: Some(chrono::DateTime::parse_from_rfc3339(t).unwrap().with_timezone(&chrono::Utc)) };
        let ids = |o: &Opts| lines(&index(), o).0.iter().map(|v| v["id"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(ids(&since("2026-12-01T12:00:00Z")),
                   ["claude:s1#1", "claude:s2#0", "claude:memory/-Users-me/home#0", "claude:memory/-w-app/rule#0", "claude:memory/-w-app/rule#1"]);
        assert_eq!(ids(&since("2027-01-01T00:00:00Z")), ["claude:s2#0"], "only the record with no time");
        assert_eq!(ids(&since("2026-01-01T00:00:00Z")).len(), 7);
    }

    #[test]
    fn thought_lines_come_first_with_all_their_parts() {
        let db = index();
        db.tx(|t| {
            t.execute_batch(
                "INSERT INTO thoughts VALUES('th_new', 'Login fix', 'fix login', '2026-12-01T10:00:00Z', '2026-12-02T10:00:00Z', 2, 2);
                 INSERT INTO thoughts VALUES('th_old', NULL, 'old work', '2026-11-01T10:00:00Z', '2026-11-01T10:00:00Z', 1, 1);
                 INSERT INTO thoughts VALUES('th_empty', NULL, 'no parts', NULL, NULL, 0, 0);
                 INSERT INTO thought_parts VALUES('th_new', 'claude:s1', 0, 2, '2026-12-01T10:00:00Z', '2026-12-02T10:00:00Z');
                 INSERT INTO thought_parts VALUES('th_new', 'claude:s2', 0, 1, '2026-12-02T09:00:00Z', '2026-12-02T09:00:00Z');
                 INSERT INTO thought_parts VALUES('th_old', 'claude:s3', 0, 1, '2026-11-01T10:00:00Z', '2026-11-01T10:00:00Z');")
        }).unwrap();
        let (got, counts) = lines(&db, &Opts::default());
        assert_eq!(counts.thoughts, 2, "a thought with no parts gives no line");
        assert_eq!(got[0], json!({
            "type": "thought", "id": "th_new", "name": "Login fix",
            "started": "2026-12-01T10:00:00.000Z", "updated": "2026-12-02T10:00:00.000Z",
            "parts": [{"session": "claude:s1", "a": 0, "z": 1}, {"session": "claude:s2", "a": 0, "z": 0}],
        }), "the name that the user gave, and the last exchange of each part");
        assert_eq!((&got[1]["id"], &got[1]["name"]), (&json!("th_old"), &json!("old work")));
        assert_eq!(got[2]["type"], "session");

        let since = Opts { since: Some(chrono::DateTime::parse_from_rfc3339("2026-12-01T12:00:00Z").unwrap().with_timezone(&chrono::Utc)) };
        let (got, counts) = lines(&db, &since);
        assert_eq!(counts.thoughts, 1);
        assert_eq!(got[0]["parts"].as_array().unwrap().len(), 2, "also the part with exchanges older than --since");
    }

    #[test]
    fn floats_are_written_short() {
        let r = Record { id: "a#0".into(), session: None, text: String::new(), embedding: Some(vec![0.1, -0.25]), created_at: None,
                         rels: Vec::new(), prs: Vec::new(), tickets: Vec::new() };
        assert!(serde_json::to_string(&Line::Memory(r)).unwrap().contains("\"embedding\":[0.1,-0.25]"));
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pond-export-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn file_lines(p: &Path) -> Vec<Value> {
        std::fs::read_to_string(p).unwrap().lines().map(|l| serde_json::from_str(l).unwrap()).collect()
    }

    #[test]
    fn a_decision_record_is_exported_with_its_reason_and_evidence() {
        let data = scratch("decisions");
        let db = store::Db::open(&data.join("store.db"), decided::SCHEMA, 1).unwrap();
        let new = decided::New {
            author: "Ana Ito", client: "codex", session: Some("s-9"), repo: Some("github.com/me/app"), cwd: "/w/app", branch: Some("main"),
            what: "do not add a retry queue", why: "the sender retries already (APP-7)",
            evidence: vec!["https://github.com/Me/App/pull/12".into(), "/w/app/src/queue.rs:40".into()], rejected: "a queue in the worker",
        };
        let old = decided::check(&decided::New { what: "an older choice", ..new.clone() }, 1_700_000_000).unwrap();
        let d = decided::check(&new, 1_797_000_000).unwrap();
        decided::add(&db, &old).unwrap();
        decided::add(&db, &d).unwrap();
        let mut got: Vec<Value> = Vec::new();
        let mut put = |l: &Line| {
            got.push(serde_json::from_str(&serde_json::to_string(l).unwrap()).unwrap());
            Ok(())
        };
        assert_eq!(run_decisions(&data, &Opts::default(), &mut fake_repos(), &mut put), Ok(2));
        assert_eq!(keys(&got[0]), ["type", "id", "author", "client", "session", "branch", "what", "why", "evidence", "rejected", "created_at",
                                   "rels", "prs", "tickets"]);
        assert_eq!(got[0], json!({
            "type": "decision", "id": d.id, "author": "Ana Ito", "client": "codex", "session": "s-9", "branch": "main",
            "what": "do not add a retry queue", "why": "the sender retries already (APP-7)",
            "evidence": ["https://github.com/Me/App/pull/12", "/w/app/src/queue.rs:40"], "rejected": "a queue in the worker",
            "created_at": "2026-12-11T14:40:00.000Z", "rels": [{"repo": "github.com/me/app", "path": "/w/app"}],
            "prs": ["github.com/me/app/pull/12"], "tickets": ["APP-7"],
        }));
        let since = Opts { since: Some(chrono::DateTime::parse_from_rfc3339("2026-01-01T00:00:00Z").unwrap().with_timezone(&chrono::Utc)) };
        let mut n = 0;
        assert_eq!(run_decisions(&data, &since, &mut fake_repos(), &mut |_| { n += 1; Ok(()) }), Ok(1));
        assert_eq!(n, 1, "--since leaves out the older record");
        let out = data.join("out.jsonl");
        let summary = export(&data, Path::new("/Users/me"), "9.9.9", &Opts::default(), Some(&out)).unwrap();
        assert!(summary.contains("2 decisions"), "{summary}");
        assert_eq!(file_lines(&out).iter().filter(|v| v["type"] == "decision").count(), 2);
        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn an_export_with_no_index_has_the_header_and_the_artifacts() {
        use std::os::unix::fs::PermissionsExt;
        let data = scratch("no-index");
        let old = artifacts::publish(&data, &artifacts::Publish { title: Some("Old"), html: "<p>old</p>", ..Default::default() }).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let cut = chrono::Utc::now();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let a = artifacts::publish(&data, &artifacts::Publish { title: Some("Plan"), html: "<p>one</p>", session: Some("claude:s1"), folder: "/w/app", ..Default::default() }).unwrap();
        let a = artifacts::publish(&data, &artifacts::Publish { html: "<p>two</p>", id: Some(&a.id), base_version: Some(1), ..Default::default() }).unwrap();

        let out = data.join("out.jsonl");
        std::fs::write(&out, "an old export").unwrap();
        std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o644)).unwrap();
        let summary = export(&data, Path::new("/Users/me"), "9.9.9", &Opts::default(), Some(&out)).unwrap();
        assert!(summary.starts_with("exported 0 thoughts, 0 session lines, 0 memory chunks, 2 artifacts"), "{summary}");
        assert!(summary.contains("index.db does not exist"), "{summary}");
        assert_eq!(std::fs::metadata(&out).unwrap().permissions().mode() & 0o777, 0o600, "also a file that was there");
        let got = file_lines(&out);
        assert_eq!(got.len(), 3);
        assert_eq!(got[0], json!({"type": "header", "pond_export": 1, "app": "9.9.9", "home": "/Users/me", "since": null}));
        assert_eq!(keys(&got[0]), ["type", "pond_export", "app", "home", "since"]);
        let v = &got[1];
        assert_eq!(keys(v), ["type", "id", "title", "version", "html", "created_at", "updated_at", "session", "rels"]);
        assert_eq!(*v, json!({"type": "artifact", "id": a.id, "title": "Plan", "version": 2, "html": "<p>two</p>", "created_at": a.created_at,
                              "updated_at": a.updated_at, "session": "claude:s1", "rels": [{"repo": null, "path": "/w/app"}]}));
        assert_eq!((&got[2]["id"], &got[2]["session"], &got[2]["rels"]), (&json!(old.id), &Value::Null, &json!([])), "no folder: no rels");

        let summary = export(&data, Path::new("/Users/me"), "9.9.9", &Opts { since: Some(cut) }, Some(&out)).unwrap();
        assert!(summary.starts_with("exported 0 thoughts, 0 session lines, 0 memory chunks, 1 artifacts"), "{summary}");
        let got = file_lines(&out);
        assert_eq!(got[0]["since"], utc(cut));
        assert_eq!(got.iter().skip(1).map(|v| v["id"].as_str().unwrap()).collect::<Vec<_>>(), [a.id.as_str()]);
        std::fs::remove_dir_all(&data).unwrap();
    }
}
