//! Which programs are newly installed: Start marks them until they are opened, as the one of 2002 does.

use std::path::PathBuf;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::shelf;

/// Nobody has to open all of them for the marks to go.
const LONG: Duration = Duration::from_secs(14 * 24 * 3600);

/// A line for each program: when it was first seen, or 0 if it isn't new, and its id.
fn file() -> PathBuf {
    // Tests must not touch what the user has.
    if cfg!(test) {
        return std::env::temp_dir().join(format!("longdays-programs-{}.txt", std::process::id()));
    }
    PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join(shelf::NAME).join("programs.txt")
}

/// The file as it is to be now, and the new ones, newest first. Without an old file, all programs were there before.
pub fn merge(old: Option<&str>, all: &[(&str, bool)], now: u64) -> (String, Vec<String>) {
    let seen: std::collections::HashMap<&str, u64> =
        old.unwrap_or_default().lines().filter_map(|l| l.split_once(' ')).filter_map(|(t, id)| Some((id, t.parse().ok()?))).collect();
    let (mut text, mut new) = (String::new(), Vec::new());
    for (id, opened) in all {
        let first = seen.get(id).copied().unwrap_or(if old.is_some() { now } else { 0 });
        let first = if *opened || first + LONG.as_secs() < now { 0 } else { first };
        text += &format!("{first} {id}\n");
        if first > 0 {
            new.push((first, id.to_string()));
        }
    }
    new.sort_by_key(|n| std::cmp::Reverse(n.0));
    (text, new.into_iter().map(|n| n.1).collect())
}

/// It isn't new any more. Windows only counts what its own Start opens.
pub fn opened(id: &str) {
    let result = std::fs::read_to_string(file()).and_then(|s| {
        let lines = s.lines().map(|l| if l.split_once(' ').is_some_and(|l| l.1 == id) { format!("0 {id}\n") } else { format!("{l}\n") });
        std::fs::write(file(), lines.collect::<String>())
    });
    if let Err(e) = result {
        eprintln!("can't keep that {id} was opened: {e}");
    }
}

/// The new ones of these programs, which come with whether they were opened already.
pub fn find(all: &[(&str, bool)]) -> Vec<String> {
    // Windows couldn't list them. With an empty file, all would be new the next time.
    if all.is_empty() {
        return Vec::new();
    }
    let old = match std::fs::read_to_string(file()) {
        Ok(s) => Some(s),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!("can't read which programs are new: {e}");
            return Vec::new();
        }
    };
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let (text, new) = merge(old.as_deref(), all, now);
    if old.as_ref() != Some(&text)
        && let Err(e) = std::fs::create_dir_all(file().parent().unwrap_or(&file())).and_then(|_| std::fs::write(file(), text))
    {
        eprintln!("can't keep which programs are new: {e}");
    }
    new
}
