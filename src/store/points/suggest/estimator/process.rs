//! Run a batch with concurrent pipe I/O. The UI owns cancellation and can reap children on exit.

use std::collections::BTreeMap;
use std::io::{self, Read as _, Write as _};
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use super::single_line;
use crate::git::{isolate_process, terminate_process};
use crate::i18n::{self, Lang};

const STDERR_PREFIX: usize = 4096;

#[derive(Default)]
pub(crate) struct Cancellation(Mutex<Running>);

#[derive(Default)]
struct Running {
    cancelled: bool,
    children: BTreeMap<u32, Child>,
}

impl Cancellation {
    pub(crate) fn cancel(&self) {
        let mut running = self.0.lock().expect("estimator children");
        running.cancelled = true;
        for (_, mut child) in std::mem::take(&mut running.children) {
            terminate_process(&mut child);
        }
    }
}

type CapturedOutput = (Vec<u8>, Vec<u8>);

pub(super) fn run(
    database: &Path,
    arguments: &[String],
    prompt: String,
    timeout_seconds: u32,
    cancellation: &Cancellation,
    lang: Lang,
    on_spawn: &impl Fn(),
) -> Result<Option<CapturedOutput>, String> {
    let (program, arguments) = arguments.split_first().expect("configured estimator program");
    let directory = tempfile::tempdir().map_err(|error| i18n::point_suggest_process_io(lang, &error))?;
    let mut command = Command::new(program);
    command
        .args(arguments)
        .current_dir(directory.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    isolate_process(&mut command);
    let start = Instant::now();
    let (pid, mut stdin, mut stdout, mut stderr) = {
        let mut running = cancellation.0.lock().expect("estimator children");
        if running.cancelled {
            return Err(i18n::point_suggest_cancelled(lang).to_owned());
        }
        if !crate::config::point_suggest_external(database, lang).map_err(|error| error.render(false, lang))? {
            return Ok(None);
        }
        let mut child = command.spawn().map_err(|error| i18n::point_suggest_start_error(lang, program, &error))?;
        on_spawn();
        let pid = child.id();
        let pipes = (
            pid,
            child.stdin.take().expect("piped estimator stdin"),
            child.stdout.take().expect("piped estimator stdout"),
            child.stderr.take().expect("piped estimator stderr"),
        );
        running.children.insert(pid, child);
        pipes
    };
    let writer = thread::spawn(move || stdin.write_all(prompt.as_bytes()));
    let output = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes)?;
        Ok::<_, io::Error>(bytes)
    });
    let prefix = Arc::new(Mutex::new(Vec::new()));
    let error_output = {
        let prefix = Arc::clone(&prefix);
        thread::spawn(move || {
            // Keep reading after the prefix so the child can finish writing.
            let mut buffer = [0; 8192];
            loop {
                let size = stderr.read(&mut buffer)?;
                if size == 0 {
                    return Ok::<_, io::Error>(());
                }
                let mut prefix = prefix.lock().expect("estimator stderr");
                let kept = size.min(STDERR_PREFIX - prefix.len());
                prefix.extend_from_slice(&buffer[..kept]);
            }
        })
    };
    let status = loop {
        {
            let mut running = cancellation.0.lock().expect("estimator children");
            let Some(child) = running.children.get_mut(&pid) else {
                return Err(i18n::point_suggest_cancelled(lang).to_owned());
            };
            let status = child.try_wait();
            let result = match status {
                Ok(Some(status)) if writer.is_finished() && output.is_finished() && error_output.is_finished() => {
                    running.children.remove(&pid);
                    break status;
                }
                Err(error) => Some(i18n::point_suggest_process_io(lang, &error)),
                _ if start.elapsed() >= Duration::from_secs(u64::from(timeout_seconds)) => Some(i18n::point_suggest_timeout(lang, timeout_seconds)),
                _ => None,
            };
            if let Some(message) = result {
                terminate_process(child);
                running.children.remove(&pid);
                return Err(with_stderr(message, &prefix.lock().expect("estimator stderr")));
            }
        }
        thread::sleep(Duration::from_millis(10));
    };
    let prefix = prefix.lock().expect("estimator stderr").clone();
    if !status.success() {
        return Err(with_stderr(i18n::point_suggest_exit(lang, status), &prefix));
    }
    let io_error = |error| with_stderr(i18n::point_suggest_process_io(lang, &error), &prefix);
    match writer.join().expect("estimator stdin writer") {
        Err(error) if error.kind() != io::ErrorKind::BrokenPipe => return Err(io_error(error)),
        _ => {}
    }
    error_output.join().expect("estimator stderr reader").map_err(io_error)?;
    let stdout = output.join().expect("estimator stdout reader").map_err(io_error)?;
    Ok(Some((stdout, prefix)))
}

pub(super) fn with_stderr(mut message: String, stderr: &[u8]) -> String {
    let excerpt = single_line(&String::from_utf8_lossy(stderr), 200);
    if !excerpt.is_empty() {
        message.push_str(" · ");
        message.push_str(&excerpt);
    }
    message
}
