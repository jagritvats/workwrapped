//! Single source of truth for where shares point people.
//! Override at build time (`WORKWRAPPED_REPO_URL=... cargo build`) or at runtime with the
//! same environment variables.

use crate::model::ShareLinks;

pub const DEFAULT_REPO_URL: &str = match option_env!("WORKWRAPPED_REPO_URL") {
    Some(v) => v,
    None => "https://github.com/jagritvats/workwrapped",
};

pub const DEFAULT_INSTALL_CMD: &str = match option_env!("WORKWRAPPED_INSTALL_CMD") {
    Some(v) => v,
    None => "npx workwrapped",
};

/// Set `WORKWRAPPED_LEADERBOARD_URL=""` at runtime to hide "Post to leaderboard".
pub const DEFAULT_LEADERBOARD_URL: &str = match option_env!("WORKWRAPPED_LEADERBOARD_URL") {
    Some(v) => v,
    None => "https://workwrapped-leaderboard.jagritvats6.workers.dev",
};

fn env_or(key: &str, default: &str) -> String {
    std::env::var(key)
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| default.to_string())
}

pub fn share_links() -> ShareLinks {
    ShareLinks {
        repo_url: env_or("WORKWRAPPED_REPO_URL", DEFAULT_REPO_URL),
        install_cmd: env_or("WORKWRAPPED_INSTALL_CMD", DEFAULT_INSTALL_CMD),
        // An explicitly empty value (WORKWRAPPED_LEADERBOARD_URL="") disables posting.
        leaderboard_url: std::env::var("WORKWRAPPED_LEADERBOARD_URL")
            .unwrap_or_else(|_| DEFAULT_LEADERBOARD_URL.to_string())
            .trim()
            .trim_end_matches('/')
            .to_string(),
    }
}
