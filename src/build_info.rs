//! Build information embedded by `build.rs`.

use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_HASH: &str = env!("RS_TICKETS_GIT_HASH");

static SHORT_VERSION: LazyLock<String> = LazyLock::new(|| {
    let version = term_graphics::version::short_version_for(VERSION, GIT_HASH);
    if GIT_HASH == "unknown" {
        format!("{version} (unknown)")
    } else {
        version
    }
});

/// The package version and short commit hash used by `--version`.
pub fn short_version() -> &'static str {
    SHORT_VERSION.as_str()
}
