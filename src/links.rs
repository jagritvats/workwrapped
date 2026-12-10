//! Single source of truth for where shares point people.
//! Override at build time (`WORKWRAPPED_REPO_URL=... cargo build`) or at runtime with the
//! same environment variables.

use crate::model::ShareLinks;

/// Placeholder until the public repo exists. Change here (or via env) before publishing.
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
        leaderboard_url: env_or("WORKWRAPPED_LEADERBOARD_URL", DEFAULT_LEADERBOARD_URL)
            .trim_end_matches('/')
            .to_string(),
    }
}
