use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    emit_git_rerun_paths(&manifest_dir);
    println!("cargo:rustc-env=RS_TICKETS_GIT_HASH={}", git_hash(&manifest_dir));
}

fn git_hash(manifest_dir: &Path) -> String {
    // A crate built from crates.io is not a git checkout, but `cargo package`
    // records the commit it was packaged from in `.cargo_vcs_info.json`.
    let vcs_info = manifest_dir.join(".cargo_vcs_info.json");
    println!("cargo:rerun-if-changed={}", vcs_info.display());
    if let Some(hash) = fs::read_to_string(&vcs_info).ok().as_deref().and_then(packaged_hash) {
        return hash;
    }
    let output = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(manifest_dir)
        .output();
    match output {
        Ok(output) if output.status.success() => {
            let hash = String::from_utf8_lossy(&output.stdout).trim().to_owned();
            if hash.is_empty() { "unknown".to_owned() } else { hash }
        }
        _ => "unknown".to_owned(),
    }
}

/// Reads `"sha1": "<40 hex>"` from `.cargo_vcs_info.json` without a JSON parser.
fn packaged_hash(contents: &str) -> Option<String> {
    let after_key = &contents[contents.find("\"sha1\"")? + "\"sha1\"".len()..];
    let value = after_key.trim_start().strip_prefix(':')?.trim_start().strip_prefix('"')?;
    let sha = &value[..value.find('"')?];
    (sha.len() >= 7 && sha.chars().all(|c| c.is_ascii_hexdigit())).then(|| sha[..7].to_owned())
}

fn emit_git_rerun_paths(manifest_dir: &Path) {
    let Some(git_dir) = resolve_git_dir(manifest_dir) else {
        return;
    };
    let common_dir = resolve_common_dir(&git_dir);
    let head = git_dir.join("HEAD");
    println!("cargo:rerun-if-changed={}", head.display());
    if let Ok(contents) = fs::read_to_string(&head)
        && let Some(reference) = contents.trim().strip_prefix("ref: ")
    {
        println!("cargo:rerun-if-changed={}", common_dir.join(reference).display());
    }
    println!("cargo:rerun-if-changed={}", common_dir.join("packed-refs").display());
}

fn resolve_git_dir(manifest_dir: &Path) -> Option<PathBuf> {
    let dot_git = manifest_dir.join(".git");
    if dot_git.is_dir() {
        return Some(dot_git);
    }
    let contents = fs::read_to_string(&dot_git).ok()?;
    let path = contents.trim().strip_prefix("gitdir: ")?;
    let path = PathBuf::from(path);
    Some(if path.is_absolute() { path } else { manifest_dir.join(path) })
}

fn resolve_common_dir(git_dir: &Path) -> PathBuf {
    let Ok(contents) = fs::read_to_string(git_dir.join("commondir")) else {
        return git_dir.to_owned();
    };
    let common_dir = PathBuf::from(contents.trim());
    if common_dir.is_absolute() {
        common_dir
    } else {
        git_dir.join(common_dir)
    }
}
