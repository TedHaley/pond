//! Folders that the user works in often and that pond does not index. The daemon finds them from the files that
//! agent sessions touched. The hooks give the agent a note to ask the user, at most once a day for each folder, and
//! the menu bar item lists them. The user's answer goes to `answer`: index the folder, or never offer it again.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

use index::Index;
use serde_json::{Value, json};

use crate::engine::Engine;

/// The window of agent activity that counts.
const WINDOW_DAYS: f64 = 14.0;
/// "Often": files touched in at least this many sessions, on at least MIN_DAYS different days.
const MIN_SESSIONS: usize = 3;
const MIN_DAYS: usize = 2;
/// The most folders that pond offers at one time.
const MAX: usize = 5;
/// A folder that the user did not answer for is offered again after this time.
const OFFER_AGAIN_SECS: f64 = 86_400.0;
/// A path with one of these parts is never offered: agent and pond data, the macOS Library, the Trash. A path
/// outside the home folder is never offered either.
const NEVER: [&str; 4] = ["/.claude/", "/.pond/", "/Library/", "/.Trash/"];

#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The absolute path of the folder.
    pub path: String,
    pub sessions: usize,
    pub days: usize,
}

static LIST: RwLock<Vec<Candidate>> = RwLock::new(Vec::new());
static OFFERED: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// Find the folders again. The engine calls this on its own thread.
pub fn refresh(ix: &Index) {
    let found = find(ix, store::now());
    *LIST.write().unwrap_or_else(|e| e.into_inner()) = found;
}

/// The folders that pond offers now.
pub fn list() -> Vec<Candidate> {
    LIST.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `~/x` for a path in the home folder.
pub fn tilde(path: &str) -> String {
    let home = store::home().to_string_lossy().to_string();
    match path.strip_prefix(&home) {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => format!("~{rest}"),
        _ => path.to_string(),
    }
}

fn under(path: &str, folder: &str) -> bool {
    path == folder || path.strip_prefix(folder).is_some_and(|r| r.starts_with('/'))
}

/// The folder that a touched file counts for: the nearest git repo above it, else its first two folders under
/// the home folder (`~/plikea/web` for `~/plikea/web/src/a.ts`), else the folder that holds it.
fn group(file: &Path, home: &Path, git: &mut HashMap<PathBuf, bool>) -> Option<PathBuf> {
    let parent = file.parent()?;
    for dir in parent.ancestors().take_while(|d| d.starts_with(home) && *d != home) {
        let is_git = *git.entry(dir.to_path_buf()).or_insert_with(|| dir.join(".git").exists());
        if is_git {
            return Some(dir.to_path_buf());
        }
    }
    let rel = parent.strip_prefix(home).ok()?;
    let mut parts = rel.components();
    let first = parts.next()?;
    Some(match parts.next() {
        Some(second) => home.join(first).join(second),
        None => home.join(first),
    })
}

/// The folders, most sessions first. A file counts when no indexed repo holds it, no folder of the `folders` or
/// `repos` settings holds it, and its folder still exists.
fn find(ix: &Index, now: f64) -> Vec<Candidate> {
    let cfg = ix.config();
    let home = cfg.home.clone();
    let since = chrono_day(now - WINDOW_DAYS * 86_400.0);
    let rows: Vec<(String, String, String)> = ix.db.read(|c| {
        let mut st = c.prepare("SELECT sf.session_id, sf.path, substr(COALESCE(s.updated, ''), 1, 10) FROM session_files sf \
                                JOIN sessions s ON s.id = sf.session_id WHERE s.updated >= ? AND sf.path <> ''")?;
        let r = st.query_map([&since], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.flatten().collect();
        Ok(r)
    }).unwrap_or_default();
    let aliases = ix.aliases();
    let expand = |list: Vec<String>| list.into_iter().map(|f| cfg.expand(&f).to_string_lossy().to_string()).collect::<Vec<_>>();
    let mut held = expand(cfg.strs("folders"));
    held.extend(expand(cfg.strs("repos")));
    let declined = expand(cfg.strs("index_declined"));
    let exclude: HashSet<String> = cfg.strs("exclude").into_iter().collect();
    let mut git = HashMap::new();
    let mut seen: HashMap<PathBuf, (HashSet<String>, HashSet<String>)> = HashMap::new();
    for (sid, path, day) in rows {
        let path = cfg.expand(&path);
        let text = path.to_string_lossy();
        if !path.is_absolute() || !path.starts_with(&home) || NEVER.iter().any(|n| text.contains(n))
            || path.components().any(|c| exclude.contains(&*c.as_os_str().to_string_lossy()))
            || aliases.locate(&text).is_some() || held.iter().any(|h| under(&text, h)) {
            continue;
        }
        let Some(folder) = group(&path, &home, &mut git) else { continue };
        let e = seen.entry(folder).or_default();
        e.0.insert(sid);
        e.1.insert(day);
    }
    let mut out: Vec<Candidate> = seen.into_iter()
        .filter(|(f, (s, d))| s.len() >= MIN_SESSIONS && d.len() >= MIN_DAYS && f.is_dir())
        .map(|(f, (s, d))| Candidate { path: f.to_string_lossy().to_string(), sessions: s.len(), days: d.len() })
        .filter(|c| !declined.iter().any(|d| under(&c.path, d)))
        .collect();
    out.sort_by(|a, b| b.sessions.cmp(&a.sessions).then_with(|| a.path.cmp(&b.path)));
    out.truncate(MAX);
    out
}

/// `YYYY-MM-DD` (UTC) of a time in seconds since 1970, the form that the start of `sessions.updated` has.
fn chrono_day(secs: f64) -> String {
    let days = (secs / 86_400.0).floor() as i64;
    // civil date from days since 1970 (Howard Hinnant's algorithm)
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}")
}

/// The note for the agent when `path` (a file or a working folder) is in a folder that pond offers, and pond did
/// not offer that folder in the last day.
pub fn offer(path: &str) -> Option<String> {
    let c = list().into_iter().find(|c| under(path, &c.path))?;
    let now = store::now();
    let mut g = OFFERED.lock().unwrap_or_else(|e| e.into_inner());
    let offered = g.get_or_insert_with(HashMap::new);
    if offered.get(&c.path).is_some_and(|at| now - at < OFFER_AGAIN_SECS) {
        return None;
    }
    offered.insert(c.path.clone(), now);
    Some(note(&c))
}

fn note(c: &Candidate) -> String {
    let p = tilde(&c.path);
    format!("pond does not index {p}. The user worked there in {} agent sessions on {} days in the last two weeks. \
             Ask the user in one short question if pond should index {p}. If yes, call the pond tool `index_folder` \
             with path \"{p}\". If no, call `index_folder` with path \"{p}\" and decline true, so that pond does not \
             ask again. Then continue the task.", c.sessions, c.days)
}

/// The user's answer for a folder: index it from now on, or (`decline`) never offer it again.
pub fn answer(e: &Arc<Engine>, path: &str, decline: bool, cwd: Option<&str>) -> Result<Value, String> {
    let cfg = e.ix.config();
    let mut abs = cfg.expand(path.trim());
    if !abs.is_absolute() {
        abs = PathBuf::from(cwd.unwrap_or(".")).join(abs);
    }
    let abs_text = abs.to_string_lossy().to_string();
    let out = if decline {
        let mut cur = cfg.strs("index_declined");
        let t = tilde(&abs_text);
        if !cur.contains(&t) {
            cur.push(t.clone());
        }
        let mut changes = serde_json::Map::new();
        changes.insert("index_declined".into(), json!(cur));
        e.change_settings(&changes)?;
        json!({"path": t, "declined": true, "note": "pond does not offer this folder again."})
    } else {
        let (answer, changes) = e.ix.mcp_index_path(&abs_text, cwd)?;
        if let Some(changes) = changes.as_object() {
            e.change_settings(changes)?;
        }
        answer
    };
    LIST.write().unwrap_or_else(|e| e.into_inner()).retain(|c| !under(&c.path, &abs_text) && !under(&abs_text, &c.path));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn day_of_a_time() {
        assert_eq!(chrono_day(0.0), "1970-01-01");
        assert_eq!(chrono_day(1_797_452_489.0), "2026-12-16");
        assert_eq!(chrono_day(951_782_400.0), "2000-02-29");
    }

    #[test]
    fn a_file_counts_for_its_repo_else_two_folders_under_home() {
        let home = std::env::temp_dir().join(format!("pond-suggest-{}", std::process::id()));
        let repo = home.join("code/app");
        std::fs::create_dir_all(repo.join(".git")).unwrap();
        std::fs::create_dir_all(repo.join("src/deep")).unwrap();
        let mut git = HashMap::new();
        assert_eq!(group(&repo.join("src/deep/a.rs"), &home, &mut git), Some(repo.clone()));
        assert_eq!(group(&home.join("plikea/web/src/a.ts"), &home, &mut git), Some(home.join("plikea/web")));
        assert_eq!(group(&home.join("notes/todo.md"), &home, &mut git), Some(home.join("notes")));
        assert_eq!(group(&home.join("top.md"), &home, &mut git), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn under_needs_a_whole_folder_name() {
        assert!(under("/a/b/c", "/a/b"));
        assert!(under("/a/b", "/a/b"));
        assert!(!under("/a/bc", "/a/b"));
    }

    #[test]
    fn the_note_names_the_tool_and_the_answers() {
        let n = note(&Candidate { path: "/x/notes".into(), sessions: 4, days: 3 });
        assert!(n.contains("4 agent sessions on 3 days") && n.contains("`index_folder`") && n.contains("decline true"));
    }
}
