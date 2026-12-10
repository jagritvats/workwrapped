//! Scrubbing helpers that keep personal paths and usernames out of every report string.
//! Owned by the collectors track; other code may call these but should not redefine them.

use regex::Regex;
use std::sync::OnceLock;

/// Usernames too generic to scrub "anywhere in a string" without mangling normal text.
const GENERIC_USERNAMES: &[&str] = &[
    "user",
    "users",
    "admin",
    "administrator",
    "root",
    "dev",
    "test",
    "owner",
    "home",
    "guest",
    "pc",
    "me",
    "default",
    "public",
    "runner",
    "ubuntu",
    "vagrant",
    "build",
    "app",
    "main",
];

/// Replace home-directory paths (Windows, MSYS `/c/Users/x`, macOS, Linux) with `~`
/// and collapse other absolute paths to their last two components.
pub fn scrub_paths(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let ctx = env_context();
    scrub_with(input, &ctx.usernames, &ctx.homes)
}

/// Convenience for optional strings.
pub fn scrub_opt(input: Option<String>) -> Option<String> {
    input.map(|s| scrub_paths(&s))
}

/// Scrub every string in a vector in place.
pub fn scrub_all(items: &mut [String]) {
    for s in items.iter_mut() {
        *s = scrub_paths(s);
    }
}

struct EnvContext {
    usernames: Vec<String>,
    homes: Vec<String>,
}

fn env_context() -> &'static EnvContext {
    static CTX: OnceLock<EnvContext> = OnceLock::new();
    CTX.get_or_init(|| {
        let mut usernames = Vec::new();
        for key in ["USERNAME", "USER", "LOGNAME"] {
            if let Ok(v) = std::env::var(key) {
                let v = v.trim().to_string();
                if !v.is_empty()
                    && !usernames
                        .iter()
                        .any(|u: &String| u.eq_ignore_ascii_case(&v))
                {
                    usernames.push(v);
                }
            }
        }
        let mut homes = Vec::new();
        for key in ["USERPROFILE", "HOME"] {
            if let Ok(v) = std::env::var(key) {
                let v = v.trim().trim_end_matches(['\\', '/']).to_string();
                if v.len() >= 4 && !homes.contains(&v) {
                    homes.push(v);
                }
            }
        }
        EnvContext { usernames, homes }
    })
}

fn home_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // C:\Users\<n>, C:/Users/<n>, C:\\Users\\<n>, /c/Users/<n>, /mnt/c/Users/<n>,
        // /Users/<n>, /home/<n>. The name segment stops at a separator, whitespace or quote.
        Regex::new(
            r#"(?i)(?:\b[a-z]:|/mnt/[a-z]|/[a-z])?[\\/]+(?:users|home)[\\/]+[^\\/\s"'`<>|:;,]+"#,
        )
        .expect("valid home regex")
    })
}

fn abs_path_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        // An absolute path (drive, `~` or root) followed by 3+ components.
        Regex::new(r#"(?:~|\b[A-Za-z]:)?(?:[\\/]+[^\\/\s"'`<>|:;,()\[\]{}]+){3,}[\\/]?"#)
            .expect("valid abs path regex")
    })
}

fn is_generic_username(name: &str) -> bool {
    name.chars().count() < 3
        || GENERIC_USERNAMES
            .iter()
            .any(|g| g.eq_ignore_ascii_case(name))
}

fn scrub_with(input: &str, usernames: &[String], homes: &[String]) -> String {
    // 1. Literal home directories (handles homes outside `Users`/`home`).
    let mut text = input.to_string();
    for home in homes {
        text = replace_home_literal(&text, home);
    }

    // 2. Pattern-based home dirs -> `~` (not inside URLs like `site.com/users/bob`).
    text = replace_home_patterns(&text);

    // 3. Collapse long absolute paths to their last two components.
    text = collapse_long_paths(&text);

    // 4. The username anywhere else (inside handles, emails, file names).
    for name in usernames {
        if !is_generic_username(name) {
            text = replace_username_tokens(&text, name);
        }
    }
    text
}

fn replace_home_patterns(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in home_regex().find_iter(text) {
        let prev = text[..m.start()].chars().next_back();
        let mid_token = prev.is_some_and(|c| {
            c.is_alphanumeric() || matches!(c, '.' | '-' | '_' | '/' | '\\' | ':')
        });
        let seg = m.as_str().rsplit(['\\', '/']).next().unwrap_or("");
        let shared = matches!(
            seg.to_ascii_lowercase().as_str(),
            "public" | "default" | "shared" | "all users"
        );
        out.push_str(&text[last..m.start()]);
        if mid_token || shared {
            out.push_str(m.as_str());
        } else {
            out.push('~');
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

fn replace_home_literal(text: &str, home: &str) -> String {
    let variants = [
        home.to_string(),
        home.replace('\\', "/"),
        home.replace('\\', "\\\\"),
    ];
    let mut out = text.to_string();
    for v in variants.iter() {
        if v.is_empty() {
            continue;
        }
        out = replace_case_insensitive(&out, v, "~", true);
    }
    out
}

/// Case-insensitive (ASCII) literal replacement. When `path_boundary` is set the match
/// must be followed by a separator, quote, whitespace or the end of the string.
fn replace_case_insensitive(text: &str, needle: &str, with: &str, path_boundary: bool) -> String {
    if needle.is_empty() || text.len() < needle.len() {
        return text.to_string();
    }
    let lower = text.to_ascii_lowercase();
    let lneedle = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find(&lneedle) {
        let start = i + rel;
        let end = start + lneedle.len();
        let next = text[end..].chars().next();
        let ok = !path_boundary
            || next.is_none_or(|c| matches!(c, '\\' | '/' | '"' | '\'' | '`') || c.is_whitespace());
        out.push_str(&text[i..start]);
        if ok {
            out.push_str(with);
        } else {
            out.push_str(&text[start..end]);
        }
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

fn collapse_long_paths(text: &str) -> String {
    let re = abs_path_regex();
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for m in re.find_iter(text) {
        let start = m.start();
        let prev = text[..start].chars().next_back();
        // Skip URLs (`https://a/b/c`), relative paths (`src/a/b/c`) and mid-token hits.
        let is_url_or_relative = prev.is_some_and(|c| {
            c.is_alphanumeric() || matches!(c, '/' | '\\' | ':' | '.' | '-' | '_' | '@' | '=')
        }) && !m.as_str().starts_with('~')
            && !starts_with_drive(m.as_str());
        if is_url_or_relative {
            continue;
        }
        let comps: Vec<&str> = m
            .as_str()
            .split(['\\', '/'])
            .filter(|s| !s.is_empty())
            .collect();
        // comps[0] may be "~" or "C:"; real components follow.
        let real: Vec<&str> = comps
            .iter()
            .copied()
            .filter(|c| *c != "~" && !is_drive(c))
            .collect();
        let is_home = m.as_str().starts_with('~');
        let collapse = if is_home {
            real.len() > 3
        } else {
            real.len() > 2
        };
        out.push_str(&text[last..start]);
        if collapse && real.len() >= 2 {
            out.push_str(&real[real.len() - 2..].join("/"));
        } else {
            out.push_str(m.as_str());
        }
        last = m.end();
    }
    out.push_str(&text[last..]);
    out
}

fn is_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn starts_with_drive(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':'
}

fn replace_username_tokens(text: &str, name: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let lname = name.to_ascii_lowercase();
    if !lower.contains(&lname) {
        return text.to_string();
    }
    let is_tok = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    let bytes = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(rel) = lower[i..].find(&lname) {
        let mut start = i + rel;
        let mut end = start + lname.len();
        while start > i && is_tok(bytes[start - 1] as char) && bytes[start - 1].is_ascii() {
            start -= 1;
        }
        while end < bytes.len() && bytes[end].is_ascii() && is_tok(bytes[end] as char) {
            end += 1;
        }
        // Keep a file extension if the token looked like `name.ext`.
        let token = &text[start..end];
        let ext = token
            .rsplit_once('.')
            .filter(|(_, e)| {
                !e.is_empty() && e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric())
            })
            .filter(|(stem, _)| stem.to_ascii_lowercase().contains(&lname))
            .map(|(_, e)| e);
        out.push_str(&text[i..start]);
        out.push_str("user");
        if let Some(e) = ext {
            out.push('.');
            out.push_str(e);
        }
        i = end;
    }
    out.push_str(&text[i..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(input: &str) -> String {
        scrub_with(input, &["alexq".to_string()], &[])
    }

    #[test]
    fn windows_and_msys_homes_become_tilde() {
        assert_eq!(
            s(r"C:\Users\alexq\notes.txt"),
            "~/notes.txt".replace('/', "\\")
        );
        assert_eq!(s("C:/Users/bob/notes.txt"), "~/notes.txt");
        assert_eq!(s("cat /c/Users/bob/x.txt"), "cat ~/x.txt");
        assert_eq!(s("/mnt/c/Users/bob/a"), "~/a");
        assert_eq!(s("/Users/alice/.zshrc"), "~/.zshrc");
        assert_eq!(s("/home/alice/.bashrc"), "~/.bashrc");
        assert_eq!(s(r"C:\\Users\\alice\\x"), r"~\\x");
        assert!(!s("ls /c/Users/bob").contains("bob"));
    }

    #[test]
    fn long_paths_collapse_to_last_two_components() {
        assert_eq!(s(r"E:\dev\proj\src\main.rs"), "src/main.rs");
        assert_eq!(
            s("timeout 170 bash -c 'until [ -s /c/Users/bob/AppData/Local/Temp/out.txt ]'"),
            "timeout 170 bash -c 'until [ -s Temp/out.txt ]'"
        );
        assert_eq!(s(r"C:\Users\bob\AppData\Local\Temp\x.log"), "Temp/x.log");
        // Short absolute paths stay.
        assert_eq!(s("/tmp/x"), "/tmp/x");
        // URLs and relative paths are untouched.
        assert_eq!(s("https://github.com/a/b/c"), "https://github.com/a/b/c");
        assert_eq!(s("src/collectors/agents.rs"), "src/collectors/agents.rs");
        assert_eq!(s("git status"), "git status");
    }

    #[test]
    fn username_is_scrubbed_anywhere() {
        assert_eq!(
            s("pushed to alexqdev/workwrapped"),
            "pushed to user/workwrapped"
        );
        assert_eq!(s("ALEXQ was here"), "user was here");
        assert_eq!(s("alexq-resume.pdf"), "user.pdf");
        // Generic names are never scrubbed anywhere.
        let out = scrub_with("the user ran dev build", &["dev".to_string()], &[]);
        assert_eq!(out, "the user ran dev build");
    }

    #[test]
    fn literal_home_outside_users_dir() {
        let out = scrub_with(
            r"D:\profiles\zed\code\a.rs",
            &[],
            &[r"D:\profiles\zed".to_string()],
        );
        assert_eq!(out, r"~\code\a.rs");
        assert_eq!(
            scrub_with("D:/profiles/zed/x", &[], &[r"D:\profiles\zed".to_string()]),
            "~/x"
        );
    }

    #[test]
    fn public_profile_is_not_home() {
        assert!(s(r"C:\Users\Public\x").contains("Public"));
        assert_eq!(s("https://x.com/users/bob"), "https://x.com/users/bob");
        assert_eq!(scrub_paths(""), "");
    }
}
