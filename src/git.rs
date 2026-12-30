//! The `git` command, run as a child process (05 §7.1). libgit2 is not used: the user's
//! credential helpers and SSH keys then work as they do for their own git.
//!
//! Every invocation sets `GIT_TERMINAL_PROMPT=0`, so that a missing credential fails instead of
//! waiting for input, and drops `GIT_DIR`, `GIT_WORK_TREE` and `GIT_INDEX_FILE`, so that a git
//! hook that runs rs-tickets does not point it at another repository.

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::OnceLock;

use crate::error::{AppError, AppResult};

/// Whether `git --version` runs. Checked once per process.
pub fn available() -> bool {
    static AVAILABLE: OnceLock<bool> = OnceLock::new();
    *AVAILABLE.get_or_init(|| base_command().arg("--version").output().is_ok_and(|output| output.status.success()))
}

fn base_command() -> Command {
    let mut command = Command::new("git");
    command
        .env("GIT_TERMINAL_PROMPT", "0")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .stdin(Stdio::null());
    command
}

/// The failure of one git command.
#[derive(Clone, Debug)]
pub struct GitFailure {
    pub args: Vec<String>,
    pub code: Option<i32>,
    pub stderr: String,
}

impl GitFailure {
    pub fn message(&self) -> String {
        let detail = self.stderr.trim();
        let detail = if detail.is_empty() {
            "no output".to_owned()
        } else {
            detail.replace('\n', " / ")
        };
        format!(
            "git {} failed ({}): {detail}",
            self.args.join(" "),
            self.code.map_or_else(|| "signal".to_owned(), |code| code.to_string())
        )
    }
}

impl From<GitFailure> for AppError {
    fn from(failure: GitFailure) -> Self {
        AppError::Invalid(failure.message())
    }
}

/// A git work tree.
#[derive(Clone, Debug)]
pub struct Repo {
    dir: PathBuf,
    /// `user.name` / `user.email` of the commits rs-tickets makes.
    identity: Option<String>,
}

impl Repo {
    pub fn new(dir: &Path) -> Self {
        Self {
            dir: dir.to_owned(),
            identity: None,
        }
    }

    /// Commits and merges are made as `rs-tickets <<email_local>@rs-tickets.invalid>`, never as
    /// the user's git identity: the ledger is pushed to a remote.
    pub fn with_identity(mut self, email_local: &str) -> Self {
        self.identity = Some(email_local.to_owned());
        self
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn is_repository(&self) -> bool {
        self.dir.join(".git").exists()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = base_command();
        command.current_dir(&self.dir);
        let email = format!("{}@rs-tickets.invalid", self.identity.as_deref().unwrap_or("local"));
        command
            .args(["-c", "user.name=rs-tickets"])
            .arg("-c")
            .arg(format!("user.email={email}"))
            .args(["-c", "commit.gpgsign=false"])
            .args(args);
        command
    }

    /// Runs git and returns its output whether it succeeded or not.
    pub fn output(&self, args: &[&str]) -> AppResult<Output> {
        self.command(args)
            .output()
            .map_err(|error| AppError::Invalid(format!("git could not be started: {error}")))
    }

    /// Runs git and preserves stdout as bytes, for NUL-delimited names and blob contents.
    pub fn check_output(&self, args: &[&str]) -> AppResult<Output> {
        let output = self.output(args)?;
        if output.status.success() {
            Ok(output)
        } else {
            Err(GitFailure {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            }
            .into())
        }
    }

    /// Runs git; a non-zero exit is a [`GitFailure`].
    pub fn run(&self, args: &[&str]) -> AppResult<Result<String, GitFailure>> {
        let output = self.output(args)?;
        Ok(if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            Err(GitFailure {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            })
        })
    }

    /// Runs git, but kills it when it has not finished by `deadline`: `None` then. Used for the
    /// fetch before a create (05 §6.1), which must not hold up the command. On Unix git runs in a
    /// process group of its own, and the whole group is killed, so that a transport helper it
    /// started (ssh, `git-remote-https`) does not stay behind.
    pub fn run_until(&self, args: &[&str], deadline: std::time::Instant) -> AppResult<Option<Result<String, GitFailure>>> {
        let mut command = self.command(args);
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        isolate_process(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| AppError::Invalid(format!("git could not be started: {error}")))?;
        let readers = [child.stdout.take().map(read_in_background), child.stderr.take().map(read_in_background)];
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if std::time::Instant::now() >= deadline {
                break None;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        let Some(status) = status else {
            terminate_process(&mut child);
            return Ok(None);
        };
        let [stdout, stderr] = readers.map(|reader| reader.and_then(|reader| reader.join().ok()).unwrap_or_default());
        Ok(Some(if status.success() {
            Ok(stdout)
        } else {
            Err(GitFailure {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                code: status.code(),
                stderr,
            })
        }))
    }

    /// Runs git and turns a failure into an error.
    pub fn check(&self, args: &[&str]) -> AppResult<String> {
        Ok(self.run(args)??)
    }

    /// Whether `git <args>` exits with 0 (for queries such as `rev-parse --verify`).
    pub fn succeeds(&self, args: &[&str]) -> AppResult<bool> {
        Ok(self.output(args)?.status.success())
    }

    /// Fetches a clone without populating its work tree (run from the parent of `dir`).
    pub fn clone_without_checkout(url: &str, branch: &str, dir: &Path) -> AppResult<Result<(), GitFailure>> {
        let mut command = base_command();
        if let Some(parent) = dir.parent() {
            command.current_dir(parent);
        }
        let target = dir.display().to_string();
        let args = ["clone", "-q", "--no-checkout", "--branch", branch, "--", url, target.as_str()];
        let output = command
            .args(args)
            .output()
            .map_err(|error| AppError::Invalid(format!("git could not be started: {error}")))?;
        Ok(if output.status.success() {
            Ok(())
        } else {
            Err(GitFailure {
                args: args.iter().map(|arg| (*arg).to_owned()).collect(),
                code: output.status.code(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            })
        })
    }

    pub(crate) fn commit_id(&self, revision: &str) -> AppResult<String> {
        Ok(self
            .check(&["rev-parse", "--verify", "--end-of-options", &format!("{revision}^{{commit}}")])?
            .trim()
            .to_owned())
    }

    /// `local` is reserved for data owned by this machine, whatever its case or entry type.
    pub(crate) fn check_ledger_tree(&self, commit: &str) -> AppResult<()> {
        let tree = self.check_output(&["ls-tree", "--name-only", "-z", commit])?;
        if let Some(entry) = tree.stdout.split(|byte| *byte == 0).find(|name| name.eq_ignore_ascii_case(b"local")) {
            return Err(AppError::TrackedLedgerLocal {
                entry: String::from_utf8_lossy(entry).into_owned(),
            });
        }
        Ok(())
    }
}

/// Reads a child's output stream to its end on a thread of its own, so that a full pipe never
/// blocks the child while it is waited for.
fn read_in_background(mut stream: impl std::io::Read + Send + 'static) -> std::thread::JoinHandle<String> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = stream.read_to_end(&mut bytes);
        String::from_utf8_lossy(&bytes).into_owned()
    })
}

/// Give a subprocess its own process group so that timeouts also stop its helpers.
pub(crate) fn isolate_process(command: &mut Command) {
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt as _;
        command.process_group(0);
    }
    #[cfg(not(unix))]
    let _ = command;
}

pub(crate) fn terminate_process(child: &mut std::process::Child) {
    #[cfg(unix)]
    {
        let _ = Command::new("kill")
            .args(["-KILL", &format!("-{}", child.id())])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}
