//! Runs a command with a timeout and keeps the end of its output.

use std::collections::VecDeque;
use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use rustix::io::Errno;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

use crate::git::REPOSITORY_VARIABLES;
use crate::output::warn;
use crate::runner::Interrupt;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// How long to wait for processes that should be gone already.
const GRACE: Duration = Duration::from_secs(5);
const OUTPUT_LIMIT: usize = 1024 * 1024;

pub(super) struct Finished {
    pub end: End,
    pub duration: Duration,
    /// stdout and stderr in the order they were written.
    pub output: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum End {
    Exited(Option<i32>),
    TimedOut,
    Interrupted,
}

pub(super) fn run(
    cmd: &str,
    dir: &Path,
    contracts: &Path,
    timeout: Duration,
    interrupt: &Interrupt,
) -> io::Result<Finished> {
    let (reader, writer) = io::pipe()?;
    let mut command = Command::new("sh");
    command
        .arg("-c")
        .arg(cmd)
        .current_dir(dir)
        .env("MILEPOST_CONTRACTS_DIR", contracts)
        .stdin(Stdio::null())
        .stdout(writer.try_clone()?)
        .stderr(writer)
        // A group of its own, so that everything the test starts can be ended.
        .process_group(0);
    // Inside a git hook these would point git at the wrong repository.
    for variable in REPOSITORY_VARIABLES {
        command.env_remove(variable);
    }
    let start = Instant::now();
    let mut child = command.spawn()?;
    // Closes our copies of the pipe, otherwise reading would never end.
    drop(command);
    let output = Output::collect(reader);

    let stopped = wait(&child, start.checked_add(timeout), interrupt)?;
    let duration = start.elapsed();
    // The child has not been reaped yet, so its group cannot belong to anyone
    // else. This also ends processes that a finished test left behind.
    let killed = kill_process_group(Pid::from_child(&child), Signal::KILL);
    if let (Err(error), Some(_)) = (killed, stopped) {
        warn(format_args!(
            "cannot end the process group of the test: {error}"
        ));
        let _ = child.kill();
    }
    let status = reap(&mut child)?;
    Ok(Finished {
        end: stopped.unwrap_or(End::Exited(status.and_then(|status| status.code()))),
        duration,
        output: output.finish(),
    })
}

/// Waits without reaping the child. Returns why it has to be stopped, or `None`
/// if it exited by itself.
fn wait(
    child: &Child,
    deadline: Option<Instant>,
    interrupt: &Interrupt,
) -> io::Result<Option<End>> {
    let options = WaitIdOptions::EXITED | WaitIdOptions::NOHANG | WaitIdOptions::NOWAIT;
    loop {
        match waitid(WaitId::Pid(Pid::from_child(child)), options) {
            Ok(Some(_)) => return Ok(None),
            Ok(None) | Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        if interrupt.is_set() {
            return Ok(Some(End::Interrupted));
        }
        if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
            return Ok(Some(End::TimedOut));
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Collects the exit status, but does not wait forever for a process that could
/// not be killed.
fn reap(child: &mut Child) -> io::Result<Option<ExitStatus>> {
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait()? {
            return Ok(Some(status));
        }
        if start.elapsed() >= GRACE {
            warn(format_args!("process {} is still running", child.id()));
            return Ok(None);
        }
        thread::sleep(POLL_INTERVAL);
    }
}

/// Reads in the background, so that the test never blocks on a full pipe.
struct Output {
    tail: Arc<Mutex<Tail>>,
    done: mpsc::Receiver<()>,
}

impl Output {
    fn collect(mut reader: impl Read + Send + 'static) -> Self {
        let tail = Arc::new(Mutex::new(Tail::default()));
        let (sender, done) = mpsc::channel();
        let shared = Arc::clone(&tail);
        thread::spawn(move || {
            let mut buffer = [0; 8192];
            loop {
                match reader.read(&mut buffer) {
                    Ok(0) => break,
                    Ok(count) => shared
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .push(&buffer[..count]),
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(_) => break,
                }
            }
            let _ = sender.send(());
        });
        Self { tail, done }
    }

    /// A process that left the group may keep the pipe open. Its further output
    /// is not waited for.
    fn finish(self) -> Vec<u8> {
        let _ = self.done.recv_timeout(GRACE);
        let mut tail = self.tail.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut *tail).into_bytes()
    }
}

/// The last [`OUTPUT_LIMIT`] bytes.
#[derive(Default)]
struct Tail {
    bytes: VecDeque<u8>,
    truncated: bool,
}

impl Tail {
    fn push(&mut self, bytes: &[u8]) {
        self.bytes.extend(bytes);
        let excess = self.bytes.len().saturating_sub(OUTPUT_LIMIT);
        if excess > 0 {
            self.bytes.drain(..excess);
            self.truncated = true;
        }
    }

    fn into_bytes(self) -> Vec<u8> {
        let mut result = Vec::new();
        if self.truncated {
            result.extend_from_slice(b"[earlier output omitted]\n");
        }
        result.extend(self.bytes);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(cmd: &str, timeout: Duration) -> Finished {
        let dir = std::env::temp_dir();
        run(cmd, &dir, &dir, timeout, &Interrupt::default()).unwrap()
    }

    #[test]
    fn exit_codes_and_merged_output() {
        let finished = sh("echo one; echo two >&2; echo three; exit 3", GRACE);
        assert_eq!(finished.end, End::Exited(Some(3)));
        assert_eq!(finished.output, b"one\ntwo\nthree\n");
        assert_eq!(sh("kill -9 $$", GRACE).end, End::Exited(None));
    }

    #[test]
    fn a_timeout_ends_the_whole_group() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("alive");
        let cmd = format!(
            "(sleep 1; touch '{}') & echo started; sleep 60",
            file.display()
        );
        let start = Instant::now();
        let finished = sh(&cmd, Duration::from_millis(300));
        assert_eq!(finished.end, End::TimedOut);
        assert_eq!(finished.output, b"started\n");
        assert!(start.elapsed() < Duration::from_secs(3));
        thread::sleep(Duration::from_millis(1200));
        assert!(!file.exists(), "a child has survived");
    }

    #[test]
    fn background_processes_do_not_outlive_the_test() {
        let start = Instant::now();
        let finished = sh("sleep 60 & echo done", GRACE);
        assert_eq!(finished.end, End::Exited(Some(0)));
        assert_eq!(finished.output, b"done\n");
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn only_the_end_of_long_output_is_kept() {
        let cmd = "head -c 3000000 /dev/zero | tr '\\0' x; echo; echo end";
        let output = sh(cmd, Duration::from_secs(60)).output;
        assert!(output.starts_with(b"[earlier output omitted]\nxxx"));
        assert!(output.ends_with(b"x\nend\n"));
        assert!(output.len() < OUTPUT_LIMIT + 100);
    }

    #[test]
    fn an_interrupt_stops_the_test() {
        let interrupt = Interrupt::default();
        let flag = interrupt.clone();
        let setter = thread::spawn(move || {
            thread::sleep(Duration::from_millis(200));
            flag.0.store(true, std::sync::atomic::Ordering::Relaxed);
        });
        let dir = std::env::temp_dir();
        let finished = run("sleep 60", &dir, &dir, Duration::from_secs(60), &interrupt).unwrap();
        assert_eq!(finished.end, End::Interrupted);
        assert!(finished.duration < Duration::from_secs(5));
        setter.join().unwrap();
    }

    #[test]
    fn an_unusable_directory_is_an_error() {
        let missing = Path::new("/nonexistent/milepost");
        let result = run("true", missing, missing, GRACE, &Interrupt::default());
        assert!(result.is_err());
    }
}
