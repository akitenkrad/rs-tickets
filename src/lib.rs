//! Library support for the `rs-tickets` command-line application.

pub mod archive;
pub mod backup;
pub mod build_info;
pub mod cli;
pub mod clock;
pub mod commands;
pub mod config;
pub mod doctor;
pub mod error;
pub(crate) mod file;
pub mod git;
pub mod i18n;
pub mod import;
pub mod jira;
pub mod markdown;
pub mod model;
pub mod obsidian;
pub mod output;
pub(crate) mod query;
pub mod snapshot;
pub mod store;
pub mod sync;
pub mod text;
pub mod tui;
pub mod views;
pub mod viz;
