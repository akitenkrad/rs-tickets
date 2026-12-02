//! Command-line argument definitions.

use std::path::PathBuf;

use clap::{Parser, Subcommand};

use crate::build_info;
use crate::i18n::Lang;

#[derive(Debug, Parser)]
#[command(name = "rs-tickets", version = build_info::short_version())]
pub struct Cli {
    /// SQLite database path.
    #[arg(long, global = true)]
    pub db: Option<PathBuf>,

    /// Emit machine-readable JSON.
    #[arg(long, global = true)]
    pub json: bool,

    /// Display language.
    #[arg(long, default_value = "en", global = true)]
    pub lang: Lang,

    /// Name recorded for write operations.
    #[arg(long, default_value = "cli", global = true)]
    pub actor: String,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Debug, Subcommand)]
pub enum Command {
    /// Check the database schema and integrity.
    Doctor,
}
