//! Crash reports. A panic writes a report to `~/.pgm-pilot/crashes`; on the next
//! launch the user can open it as a pre-filled GitHub issue, which they read and
//! submit themselves. Nothing is sent automatically.

use std::path::{Path, PathBuf};

pub const ISSUES: &str = "https://github.com/Samuel-Roach/pgm-pilot/issues/new";

fn dir() -> Option<PathBuf> {
    std::env::home_dir().map(|h| h.join(".pgm-pilot").join("crashes"))
}

/// Replaces the home folder with `~`, so reports don't carry the user's name.
pub fn redact(text: &str) -> String {
    match std::env::home_dir().map(|h| h.display().to_string()).filter(|h| h.len() > 1) {
        Some(home) => text.replace(&home, "~"),
        None => text.to_string(),
    }
}

/// Writes a report for every panic, then lets the usual handling go on.
pub fn install_hook() {
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let message = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_else(|| "(no message)".into());
        let location = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let backtrace = std::backtrace::Backtrace::force_capture();
        let report = format!(
            "PGM Pilot {}\n{} {}\n\nPanic on thread '{thread}' at {location}:\n{message}\n\nBacktrace:\n{backtrace}\n",
            env!("CARGO_PKG_VERSION"),
            std::env::consts::OS,
            std::env::consts::ARCH,
        );
        if let Some(d) = dir() {
            let _ = std::fs::create_dir_all(&d);
            let _ = std::fs::write(d.join(format!("crash-{}.txt", crate::recovery::now())), redact(&report));
        }
        default(info);
    }));
}

/// The newest report not yet shown to the user.
pub fn pending() -> Option<PathBuf> {
    let mut reports: Vec<PathBuf> = std::fs::read_dir(dir()?).ok()?.filter_map(|e| e.ok().map(|e| e.path())).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    reports.sort();
    reports.pop()
}

/// Marks every waiting report as seen, keeping them on disk, and returns where
/// `report` went.
pub fn mark_seen(report: &Path) -> PathBuf {
    let moved = report.parent().map(|d| d.join("seen")).zip(report.file_name()).map(|(s, n)| s.join(n)).unwrap_or_else(|| report.to_path_buf());
    let Some(d) = dir() else { return moved };
    let seen = d.join("seen");
    let _ = std::fs::create_dir_all(&seen);
    for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
        let p = e.path();
        if p.extension().is_some_and(|x| x == "txt") {
            let _ = std::fs::rename(&p, seen.join(e.file_name()));
        }
    }
    moved
}

fn encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// A new-issue link with the title and body filled in. The body is cut to keep
/// the link within what browsers and GitHub accept.
pub fn issue_url(title: &str, body: &str) -> String {
    let mut body = body.to_string();
    if body.len() > 5000 {
        let mut cut = 5000;
        while !body.is_char_boundary(cut) {
            cut -= 1;
        }
        body.truncate(cut);
        body.push_str("\n… (cut; the full report is in ~/.pgm-pilot/crashes)");
    }
    format!("{ISSUES}?title={}&body={}", encode(title), encode(&body))
}

/// The issue for a crash report: what the user was doing, then the report.
pub fn crash_issue_url(report: &Path) -> String {
    let text = std::fs::read_to_string(report).unwrap_or_default();
    let first = text.lines().find(|l| l.starts_with("Panic")).map(|_| text.lines().skip_while(|l| !l.starts_with("Panic")).nth(1).unwrap_or("")).unwrap_or("");
    let title = format!("Crash: {}", first.chars().take(80).collect::<String>());
    let body = format!("**What were you doing when it happened?**\n\n\n\n**Report**\n\n```\n{}\n```\n", text.trim());
    issue_url(&title, &body)
}

/// A blank problem report with the version filled in (Help › Report a Problem).
pub fn problem_url() -> String {
    let body = format!("**What happened?**\n\n\n\n**What did you expect?**\n\n\n\nPGM Pilot {} on {} {}\n", env!("CARGO_PKG_VERSION"), std::env::consts::OS, std::env::consts::ARCH);
    issue_url("", &body)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_are_encoded_and_bounded() {
        let url = issue_url("Crash: index out of bounds", "a b&c=d\n```");
        assert!(url.starts_with(ISSUES));
        assert!(url.contains("title=Crash%3A%20index%20out%20of%20bounds"));
        assert!(url.contains("body=a%20b%26c%3Dd%0A%60%60%60"));
        let long = issue_url("t", &"é".repeat(4000));
        assert!(long.len() < 5000 * 6 + 400);
    }

    #[test]
    fn the_home_folder_is_hidden() {
        if let Some(home) = std::env::home_dir() {
            let text = format!("at {}/dev/map/map.xml", home.display());
            assert_eq!(redact(&text), "at ~/dev/map/map.xml");
        }
    }
}
