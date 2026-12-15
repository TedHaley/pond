//! The local artifact store. An artifact is one static HTML page with versions.
//!
//! Each artifact has a folder `<data>/artifacts/<id>/`. The id is a UUID v4. `meta.json` holds the title, the
//! live version and the times. `v<n>.html` holds version n. Versions start at 1 and never change. Only the user
//! can read the files (mode 0600). Nothing here uses the network.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

/// The folder of the store in the data folder.
pub const DIR: &str = "artifacts";
/// The maximum length of a title, in characters, after trim.
pub const TITLE_MAX: usize = 200;
/// The maximum size of the HTML of one version, in bytes (2 MiB).
pub const HTML_MAX: usize = 2 << 20;

/// The contents of `meta.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    pub id: String,
    pub title: String,
    /// The live version.
    pub version: u32,
    /// RFC 3339, UTC.
    pub created_at: String,
    /// RFC 3339, UTC.
    pub updated_at: String,
    /// The session of the agent that published the live version, in the form of the index (`claude:<uuid>`).
    pub session: Option<String>,
    /// The working folder of the caller. Empty when it is not known.
    #[serde(default)]
    pub folder: String,
}

/// One call of `publish`.
#[derive(Debug, Clone, Default)]
pub struct Publish<'a> {
    /// None keeps the title of an artifact that exists.
    pub title: Option<&'a str>,
    pub html: &'a str,
    /// None makes a new artifact.
    pub id: Option<&'a str>,
    /// The live version that the caller read. `publish` needs it when `id` is set.
    pub base_version: Option<u32>,
    pub session: Option<&'a str>,
    pub folder: &'a str,
}

// Two threads of the daemon must not give the same version number to two pages.
static WRITE: Mutex<()> = Mutex::new(());

/// `id` in lowercase when it has the form of a UUID (8-4-4-4-12 hex digits). Each path of the store comes from
/// this value, so an id can never name a file outside the store.
pub fn valid_id(id: &str) -> Option<String> {
    let b = id.as_bytes();
    let ok = b.len() == 36 && b.iter().enumerate().all(|(i, c)| match i {
        8 | 13 | 18 | 23 => *c == b'-',
        _ => c.is_ascii_hexdigit(),
    });
    ok.then(|| id.to_ascii_lowercase())
}

fn checked_id(id: &str) -> Result<String, String> {
    valid_id(id.trim()).ok_or_else(|| format!("\"{id}\" is not an artifact id (a UUID)"))
}

/// A new UUID v4 from the random source of the system.
fn new_id() -> Result<String, String> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b))
        .map_err(|e| format!("read /dev/urandom: {e}"))?;
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..]))
}

fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

fn root(data: &Path) -> PathBuf {
    data.join(DIR)
}

fn version_file(dir: &Path, version: u32) -> PathBuf {
    dir.join(format!("v{version}.html"))
}

/// Write `bytes` to `path` through a temporary file and a rename, so that a reader never gets half a file.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::os::unix::fs::OpenOptionsExt;
    let err = |e: std::io::Error| format!("write {}: {e}", path.display());
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp).map_err(err)?;
    f.write_all(bytes).and_then(|_| f.sync_all()).map_err(err)?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        err(e)
    })
}

fn private_dir(dir: &Path) -> Result<(), String> {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(dir).map_err(|e| format!("make {}: {e}", dir.display()))
}

fn read_meta(dir: &Path) -> Result<Option<Meta>, String> {
    let p = dir.join("meta.json");
    match std::fs::read_to_string(&p) {
        Ok(t) => serde_json::from_str(&t).map(Some).map_err(|e| format!("{}: {e}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("read {}: {e}", p.display())),
    }
}

fn checked_title(title: &str) -> Result<String, String> {
    let t = title.trim();
    match t.chars().count() {
        0 => Err("the title is empty".into()),
        n if n > TITLE_MAX => Err(format!("the title has {n} characters; the maximum is {TITLE_MAX}")),
        _ => Ok(t.to_string()),
    }
}

/// The meta of one artifact. None when no artifact has this id. Err when `id` is not a UUID.
pub fn meta(data: &Path, id: &str) -> Result<Option<Meta>, String> {
    read_meta(&root(data).join(checked_id(id)?))
}

/// The meta of one artifact and the HTML of `version` (None: the live version). None when the artifact or the
/// version does not exist.
pub fn read(data: &Path, id: &str, version: Option<u32>) -> Result<Option<(Meta, u32, String)>, String> {
    let dir = root(data).join(checked_id(id)?);
    let Some(m) = read_meta(&dir)? else { return Ok(None) };
    let v = version.unwrap_or(m.version);
    if v == 0 || v > m.version {
        return Ok(None);
    }
    match std::fs::read_to_string(version_file(&dir, v)) {
        Ok(html) => Ok(Some((m, v, html))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("read version {v} of {}: {e}", m.id)),
    }
}

/// Make a new artifact, or add a version to the artifact `p.id`. Ok is the new meta.
pub fn publish(data: &Path, p: &Publish) -> Result<Meta, String> {
    if p.html.trim().is_empty() {
        return Err("the HTML is empty".into());
    }
    if p.html.len() > HTML_MAX {
        return Err(format!("the HTML has {} bytes; the maximum is {HTML_MAX} (2 MiB)", p.html.len()));
    }
    let title = p.title.filter(|t| !t.trim().is_empty()).map(checked_title).transpose()?;
    let session = p.session.map(str::trim).filter(|s| !s.is_empty()).map(String::from);
    let _lock = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    let at = now();
    let (dir, meta) = match p.id {
        None => {
            if p.base_version.is_some() {
                return Err("base_version needs the id of an artifact".into());
            }
            let id = new_id()?;
            let m = Meta {
                title: title.ok_or("a new artifact needs a title")?,
                version: 1, created_at: at.clone(), updated_at: at, session, folder: p.folder.to_string(), id,
            };
            (root(data).join(&m.id), m)
        }
        Some(id) => {
            let id = checked_id(id)?;
            let dir = root(data).join(&id);
            let old = read_meta(&dir)?.ok_or_else(|| format!("no artifact has the id {id}"))?;
            if p.base_version != Some(old.version) {
                return Err(match p.base_version {
                    Some(b) => format!("base_version is {b}, but the live version of {id} is {}. Read version {} and publish again \
                                        with base_version {}.", old.version, old.version, old.version),
                    None => format!("a new version needs base_version. The live version of {id} is {}.", old.version),
                });
            }
            let m = Meta {
                title: title.unwrap_or(old.title),
                version: old.version + 1,
                updated_at: at,
                session: session.or(old.session),
                folder: if p.folder.is_empty() { old.folder } else { p.folder.to_string() },
                id, created_at: old.created_at,
            };
            (dir, m)
        }
    };
    private_dir(&dir)?;
    // The page goes first. A stop before the meta is written leaves the old live version, not a version without a page.
    write_private(&version_file(&dir, meta.version), p.html.as_bytes())?;
    let text = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    write_private(&dir.join("meta.json"), format!("{text}\n").as_bytes())?;
    Ok(meta)
}

/// All artifacts, newest first. `query` keeps the titles that contain it; case does not count.
pub fn list(data: &Path, query: Option<&str>) -> Vec<Meta> {
    let q = query.map(|q| q.trim().to_lowercase()).filter(|q| !q.is_empty());
    let mut out: Vec<Meta> = std::fs::read_dir(root(data)).into_iter().flatten().flatten()
        .filter(|e| valid_id(&e.file_name().to_string_lossy()).is_some())
        .filter_map(|e| read_meta(&e.path()).ok().flatten())
        .filter(|m| q.as_deref().is_none_or(|q| m.title.to_lowercase().contains(q)))
        .collect();
    out.sort_by(|a, b| b.updated_at.cmp(&a.updated_at).then_with(|| a.id.cmp(&b.id)));
    out
}

/// Remove the folder of one artifact, with all its versions.
pub fn delete(data: &Path, id: &str) -> Result<(), String> {
    let id = checked_id(id)?;
    let dir = root(data).join(&id);
    let _lock = WRITE.lock().unwrap_or_else(|e| e.into_inner());
    if !dir.join("meta.json").is_file() {
        return Err(format!("no artifact has the id {id}"));
    }
    std::fs::remove_dir_all(&dir).map_err(|e| format!("remove {}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Scratch {
            let d = std::env::temp_dir().join(format!("pond-artifacts-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&d);
            std::fs::create_dir_all(&d).unwrap();
            Scratch(d)
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn page<'a>(title: &'a str, html: &'a str) -> Publish<'a> {
        Publish { title: Some(title), html, ..Default::default() }
    }

    fn mode(p: &Path) -> u32 {
        std::fs::metadata(p).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn a_new_artifact_has_version_1_and_private_files() {
        let s = Scratch::new("create");
        let m = publish(&s.0, &Publish { session: Some("claude:abc"), folder: "/w/app", ..page("  Plan  ", "<h1>a</h1>") }).unwrap();
        assert_eq!((m.title.as_str(), m.version, m.session.as_deref(), m.folder.as_str()), ("Plan", 1, Some("claude:abc"), "/w/app"));
        assert_eq!(valid_id(&m.id).as_deref(), Some(m.id.as_str()));
        assert_eq!(m.id.as_bytes()[14], b'4', "a UUID of version 4: {}", m.id);
        assert_eq!(m.created_at, m.updated_at);
        assert!(chrono::DateTime::parse_from_rfc3339(&m.created_at).is_ok() && m.created_at.ends_with('Z'));
        let dir = s.0.join(DIR).join(&m.id);
        assert_eq!(mode(&dir.join("meta.json")), 0o600);
        assert_eq!(mode(&dir.join("v1.html")), 0o600);
        let on_disk: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("meta.json")).unwrap()).unwrap();
        let keys: Vec<&str> = on_disk.as_object().unwrap().keys().map(String::as_str).collect();
        assert_eq!(keys, ["id", "title", "version", "created_at", "updated_at", "session", "folder"]);
        let names: Vec<String> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        assert_eq!(names.len(), 2, "no temporary file stays: {names:?}");
        assert_eq!(read(&s.0, &m.id, None).unwrap(), Some((m.clone(), 1, "<h1>a</h1>".to_string())));
        assert_eq!(meta(&s.0, &m.id.to_uppercase()).unwrap(), Some(m));
    }

    #[test]
    fn a_new_version_keeps_the_old_one() {
        let s = Scratch::new("version");
        let a = publish(&s.0, &Publish { session: Some("claude:one"), folder: "/w/app", ..page("Plan", "one") }).unwrap();
        let b = publish(&s.0, &Publish { title: None, html: "two", id: Some(&a.id), base_version: Some(1), ..Default::default() }).unwrap();
        assert_eq!((b.version, b.title.as_str(), b.created_at.as_str()), (2, "Plan", a.created_at.as_str()));
        assert_eq!((b.session.as_deref(), b.folder.as_str()), (Some("claude:one"), "/w/app"), "an unknown caller keeps the old values");
        let c = publish(&s.0, &Publish { id: Some(&a.id), base_version: Some(2), session: Some("claude:two"), ..page("Plan B", "three") }).unwrap();
        assert_eq!((c.version, c.title.as_str(), c.session.as_deref()), (3, "Plan B", Some("claude:two")));
        assert_eq!(read(&s.0, &a.id, Some(1)).unwrap().unwrap().2, "one");
        assert_eq!(read(&s.0, &a.id, Some(2)).unwrap().unwrap().2, "two");
        let (live, v, html) = read(&s.0, &a.id, None).unwrap().unwrap();
        assert_eq!((live.version, v, html.as_str()), (3, 3, "three"));
        assert_eq!(read(&s.0, &a.id, Some(4)).unwrap(), None);
        assert_eq!(read(&s.0, &a.id, Some(0)).unwrap(), None);
    }

    #[test]
    fn a_wrong_base_version_names_the_live_version() {
        let s = Scratch::new("conflict");
        let a = publish(&s.0, &page("Plan", "one")).unwrap();
        publish(&s.0, &Publish { id: Some(&a.id), base_version: Some(1), ..page("Plan", "two") }).unwrap();
        let stale = publish(&s.0, &Publish { id: Some(&a.id), base_version: Some(1), ..page("Plan", "late") }).unwrap_err();
        assert!(stale.contains("live version") && stale.contains("is 2"), "{stale}");
        let none = publish(&s.0, &Publish { id: Some(&a.id), ..page("Plan", "late") }).unwrap_err();
        assert!(none.contains("is 2"), "{none}");
        assert_eq!(read(&s.0, &a.id, None).unwrap().unwrap().2, "two", "a conflict writes nothing");
        assert!(!s.0.join(DIR).join(&a.id).join("v3.html").exists());
        assert!(publish(&s.0, &Publish { base_version: Some(1), ..page("Plan", "x") }).is_err(), "base_version with no id");
        let unknown = "00000000-0000-4000-8000-000000000000";
        assert!(publish(&s.0, &Publish { id: Some(unknown), base_version: Some(1), ..page("Plan", "x") }).unwrap_err().contains("no artifact"));
    }

    #[test]
    fn the_limits_hold() {
        let s = Scratch::new("limits");
        assert!(publish(&s.0, &page("   ", "x")).is_err(), "an empty title");
        assert!(publish(&s.0, &Publish { html: "x", ..Default::default() }).is_err(), "no title");
        assert!(publish(&s.0, &page(&"é".repeat(TITLE_MAX + 1), "x")).is_err());
        assert!(publish(&s.0, &page(&"é".repeat(TITLE_MAX), "x")).is_ok(), "the limit counts characters, not bytes");
        assert!(publish(&s.0, &page("t", " \n")).is_err(), "empty HTML");
        assert!(publish(&s.0, &page("t", &"a".repeat(HTML_MAX + 1))).unwrap_err().contains("2 MiB"));
        assert!(publish(&s.0, &page("t", &"a".repeat(HTML_MAX))).is_ok());
        assert_eq!(list(&s.0, None).len(), 2, "a refused page makes no artifact");
    }

    #[test]
    fn list_is_newest_first_and_filters_by_title() {
        let s = Scratch::new("list");
        assert!(list(&s.0, None).is_empty(), "no store folder is an empty list");
        let a = publish(&s.0, &page("Road map", "a")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        let b = publish(&s.0, &page("Budget", "b")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        assert_eq!(list(&s.0, None).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [b.id.as_str(), a.id.as_str()]);
        publish(&s.0, &Publish { id: Some(&a.id), base_version: Some(1), ..page("Road map", "a2") }).unwrap();
        assert_eq!(list(&s.0, None)[0].id, a.id, "a new version moves the artifact to the top");
        assert_eq!(list(&s.0, Some("ROAD")).iter().map(|m| m.id.as_str()).collect::<Vec<_>>(), [a.id.as_str()]);
        assert!(list(&s.0, Some("none")).is_empty());
        std::fs::create_dir_all(s.0.join(DIR).join("not-an-id")).unwrap();
        assert_eq!(list(&s.0, Some(" ")).len(), 2, "a folder that is no id is not an artifact");
    }

    #[test]
    fn delete_removes_the_folder() {
        let s = Scratch::new("delete");
        let a = publish(&s.0, &page("Plan", "one")).unwrap();
        delete(&s.0, &a.id).unwrap();
        assert!(!s.0.join(DIR).join(&a.id).exists());
        assert_eq!(meta(&s.0, &a.id).unwrap(), None);
        assert!(delete(&s.0, &a.id).unwrap_err().contains("no artifact"));
    }

    #[test]
    fn a_bad_id_never_reaches_the_filesystem() {
        let s = Scratch::new("bad-id");
        std::fs::write(s.0.join("meta.json"), "{}").unwrap();
        for id in ["", "..", "../..", "../../etc", "a/b", "00000000-0000-4000-8000-00000000000", "00000000-0000-4000-8000-0000000000000",
                   "0000000g-0000-4000-8000-000000000000", "00000000_0000_4000_8000_000000000000", "00000000-0000-4000-8000-00000000000/",
                   "%2e%2e", "00000000-0000-4000-8000-000000000000/../x"] {
            assert_eq!(valid_id(id), None, "{id}");
            assert!(meta(&s.0, id).is_err(), "{id}");
            assert!(read(&s.0, id, None).is_err(), "{id}");
            assert!(delete(&s.0, id).is_err(), "{id}");
            assert!(publish(&s.0, &Publish { id: Some(id), base_version: Some(1), ..page("t", "x") }).is_err(), "{id}");
        }
        assert!(s.0.join("meta.json").exists(), "a bad id deleted nothing");
        assert!(!s.0.join(DIR).exists(), "a bad id made no folder");
    }
}
