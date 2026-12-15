//! `pond cloud <args...>`: run the separate `pond-cloud` add-on with the same arguments. pond itself sends
//! nothing on the network and does not read the arguments.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

/// The name of the add-on on PATH.
pub const ADDON: &str = "pond-cloud";
/// The exit code when the add-on is not found, as a shell gives for a command that it cannot find.
pub const NOT_FOUND: i32 = 127;

pub const NOT_FOUND_NOTE: &str = "`pond cloud` needs the separate pond-cloud add-on, and pond did not find it.\n\
pond sends nothing without it: your sessions, memories and artifacts stay on this Mac.\n\
Put pond-cloud on your PATH, or set POND_CLOUD_BIN to its path.";

fn is_program(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

/// The add-on to run: `bin` (the value of POND_CLOUD_BIN) when it is set, else the first `pond-cloud` program
/// in the folders of `path` (the value of PATH). A POND_CLOUD_BIN that names no program gives None: PATH is not
/// a fallback for it, so that a wrong value does not run another program.
pub fn find(bin: Option<&OsStr>, path: Option<&OsStr>) -> Option<PathBuf> {
    if let Some(b) = bin.filter(|b| !b.is_empty()) {
        return Some(PathBuf::from(b)).filter(|p| is_program(p));
    }
    std::env::split_paths(path?).filter(|d| !d.as_os_str().is_empty()).map(|d| d.join(ADDON)).find(|p| is_program(p))
}

/// The time of the last sync of the add-on, from `<home>/.pond-cloud/state.json`. None when the add-on did no
/// sync on this Mac. pond only reads the time: it shows whether this Mac sends records to a hosted pond.
pub fn last_sync(home: &Path) -> Option<String> {
    let text = std::fs::read_to_string(home.join(".pond-cloud").join("state.json")).ok()?;
    let v: serde_json::Value = serde_json::from_str(&text).ok()?;
    v["last_sync"].as_str().filter(|t| !t.is_empty()).map(String::from)
}

/// What the add-on wrote about the hosted pond in `<home>/.pond-cloud/state.json`: the time of the last sync,
/// the address of the server, and the counts of the member's library there. A value that the file does not
/// have is null. The address is given only when it is an http or https address, because the menu opens it.
pub fn status(home: &Path) -> serde_json::Value {
    let v: serde_json::Value = std::fs::read_to_string(home.join(".pond-cloud").join("state.json"))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let url = v["url"].as_str().filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    serde_json::json!({
        "last_sync": v["last_sync"].as_str().filter(|t| !t.is_empty()),
        "url": url,
        "topics": v["library"]["topics"].as_u64(),
        "pending": v["library"]["pending"].as_u64(),
    })
}

/// Replace this process with the add-on. It gets `args` as they are, and POND_BIN (the path of this program,
/// unless the variable is set) so that it calls the same pond. Returns only on failure, with the exit code.
pub fn run(args: &[OsString]) -> i32 {
    use std::os::unix::process::CommandExt;
    let Some(addon) = find(std::env::var_os("POND_CLOUD_BIN").as_deref(), std::env::var_os("PATH").as_deref()) else {
        eprintln!("{NOT_FOUND_NOTE}");
        return NOT_FOUND;
    };
    let mut cmd = std::process::Command::new(&addon);
    cmd.args(args);
    if std::env::var_os("POND_BIN").is_none() && let Ok(me) = std::env::current_exe() {
        cmd.env("POND_BIN", me);
    }
    let err = cmd.exec();
    eprintln!("pond did not start {}: {err}", addon.display());
    126
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pond-cloud-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn program(p: &Path, mode: u32) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(p, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    #[test]
    fn the_variable_wins_and_path_is_searched_in_order() {
        let d = scratch("find");
        let (a, b, own) = (d.join("a").join(ADDON), d.join("b").join(ADDON), d.join("own").join("my-addon"));
        program(&a, 0o644);
        program(&b, 0o755);
        program(&own, 0o755);
        std::fs::create_dir_all(d.join("c").join(ADDON)).unwrap();
        let path = std::env::join_paths([d.join("none"), d.join("c"), d.join("a"), d.join("b")]).unwrap();
        assert_eq!(find(None, Some(&path)), Some(b.clone()), "a file that is no program, and a folder, do not count");
        assert_eq!(find(Some(OsStr::new("")), Some(&path)), Some(b), "an empty variable is not set");
        assert_eq!(find(Some(own.as_os_str()), Some(&path)), Some(own));
        assert_eq!(find(Some(d.join("gone").as_os_str()), Some(&path)), None, "a wrong variable does not fall back to PATH");
        assert_eq!(find(None, Some(d.join("a").as_os_str())), None);
        assert_eq!(find(None, None), None);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_last_sync_comes_from_the_state_file_of_the_add_on() {
        let home = scratch("state");
        assert_eq!(last_sync(&home), None, "no add-on folder");
        let dir = home.join(".pond-cloud");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("state.json"), r#"{"last_sync":null,"artifacts":{}}"#).unwrap();
        assert_eq!(last_sync(&home), None, "the add-on did no sync yet");
        std::fs::write(dir.join("state.json"), r#"{"last_sync":"2026-12-12T10:00:00Z","artifacts":{}}"#).unwrap();
        assert_eq!(last_sync(&home).as_deref(), Some("2026-12-12T10:00:00Z"));
        std::fs::write(dir.join("state.json"), "not json").unwrap();
        assert_eq!(last_sync(&home), None);
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_status_gives_the_address_and_the_library_counts() {
        let home = scratch("status");
        assert_eq!(status(&home)["last_sync"], serde_json::Value::Null, "no add-on folder");
        let dir = home.join(".pond-cloud");
        std::fs::create_dir_all(&dir).unwrap();
        let file = r#"{"last_sync":"2026-12-12T10:00:00Z","url":"https://pond.example","library":{"topics":7,"pending":2}}"#;
        std::fs::write(dir.join("state.json"), file).unwrap();
        let s = status(&home);
        assert_eq!(s["last_sync"], "2026-12-12T10:00:00Z");
        assert_eq!(s["url"], "https://pond.example");
        assert_eq!((s["topics"].as_u64(), s["pending"].as_u64()), (Some(7), Some(2)));
        std::fs::write(dir.join("state.json"), r#"{"last_sync":"2026-12-12T10:00:00Z","url":"file:///etc/passwd"}"#).unwrap();
        assert_eq!(status(&home)["url"], serde_json::Value::Null, "the menu opens only a web address");
        std::fs::remove_dir_all(&home).unwrap();
    }

    #[test]
    fn the_note_says_what_is_missing_and_that_nothing_is_sent() {
        assert!(NOT_FOUND_NOTE.contains("pond-cloud add-on"));
        assert!(NOT_FOUND_NOTE.contains("sends nothing without it"));
        assert!(NOT_FOUND_NOTE.contains("POND_CLOUD_BIN"));
        assert_eq!(NOT_FOUND, 127);
    }
}
