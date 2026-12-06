//! Build information embedded by `build.rs`.

use std::sync::LazyLock;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub const GIT_HASH: &str = env!("RS_TICKETS_GIT_HASH");

static SHORT_VERSION: LazyLock<String> =
    LazyLock::new(|| term_graphics::version::short_version_for(VERSION, GIT_HASH));

/// The package version used by `--version`, followed by the short commit hash when the build knows it.
pub fn short_version() -> &'static str {
    SHORT_VERSION.as_str()
}
