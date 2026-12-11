//! Running package manager commands safely: a timeout, cancelling work
//! the user no longer wants (e.g. a search for an old query), and turning
//! failures into short messages the app can show.
//!
//! Cancellation and error collection are per thread: a worker thread runs
//! its backend calls inside [`within`], and every command started from
//! there is killed when its [`Job`] is cancelled.

use std::cell::RefCell;
use std::ffi::OsStr;
use std::io::Read;
#[cfg(unix)]
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

/// Longest a single command may run (AUR / network lookups included).
const TIMEOUT: Duration = Duration::from_secs(90);

/// stderr lines that only mean "nothing found", not a failure.
const NOT_ERRORS: &[&str] = &[
    "no matching",
    "no matches",
    "no packages found",
    "nothing found",
    "all snaps up to date",
    "there are no updates",
];

#[cfg(unix)]
extern "C" {
    /// libc `kill(2)`; a negative pid signals the whole process group.
    fn kill(pid: i32, sig: i32) -> i32;
}
#[cfg(unix)]
const SIGKILL: i32 = 9;

/// Kill a command and everything it started (no-op if it is already gone).
/// On Unix each command runs in its own process group, whose id is the
/// command's pid.
#[cfg(unix)]
fn kill_tree(pgid: u32) {
    if let Ok(pid) = i32::try_from(pgid) {
        // SAFETY: plain syscall with integer arguments; pid > 0 so -pid
        // targets exactly the group we created for this command.
        unsafe {
            kill(-pid, SIGKILL);
        }
    }
}

/// Kill a command and everything it started (no-op if it is already gone).
/// Windows has no process groups to signal: `taskkill /T` walks the tree
/// (`npm.cmd` runs node under cmd.exe, choco runs installers), so a
/// grandchild doesn't keep our output pipes open after a cancel.
#[cfg(windows)]
fn kill_tree(pid: u32) {
    let _ = Command::new("taskkill")
        .args(["/T", "/F", "/PID", &pid.to_string()])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// Set when the app quits: nothing new starts and running commands stop.
static SHUTDOWN: AtomicBool = AtomicBool::new(false);
/// Pids (process groups on Unix) of the commands currently running.
static RUNNING: Mutex<Vec<u32>> = Mutex::new(Vec::new());

/// Stop every command still running (called when the app quits), so no
/// package manager is left running in the background.
pub fn shutdown() {
    SHUTDOWN.store(true, Ordering::SeqCst);
    let groups = std::mem::take(&mut *RUNNING.lock().unwrap_or_else(|e| e.into_inner()));
    groups.into_iter().for_each(kill_tree);
}

fn track(pid: u32, add: bool) {
    let mut running = RUNNING.lock().unwrap_or_else(|e| e.into_inner());
    if add {
        running.push(pid);
    } else {
        running.retain(|&p| p != pid);
    }
}

/// A unit of background work that becomes cancelled as soon as the shared
/// counter moves past the value it was created with.
#[derive(Clone)]
pub struct Job {
    current: Arc<AtomicU64>,
    gen: u64,
}

impl Job {
    pub fn new(current: &Arc<AtomicU64>) -> Self {
        Job { current: current.clone(), gen: current.load(Ordering::SeqCst) }
    }

    fn cancelled(&self) -> bool {
        self.current.load(Ordering::SeqCst) != self.gen
    }
}

#[derive(Default)]
struct Ctx {
    job: Option<Job>,
    errors: Vec<String>,
}

thread_local! {
    static CTX: RefCell<Ctx> = RefCell::new(Ctx::default());
}

/// Run `f` as part of `job` and return its result together with the
/// errors reported by the commands it ran.
pub fn within<T>(job: Option<Job>, f: impl FnOnce() -> T) -> (T, Vec<String>) {
    CTX.with(|c| *c.borrow_mut() = Ctx { job, errors: Vec::new() });
    let value = f();
    let errors = CTX.with(|c| std::mem::take(&mut *c.borrow_mut()).errors);
    (value, errors)
}

fn cancelled() -> bool {
    SHUTDOWN.load(Ordering::SeqCst) || CTX.with(|c| c.borrow().job.as_ref().is_some_and(Job::cancelled))
}

fn report(msg: String) {
    CTX.with(|c| {
        let errors = &mut c.borrow_mut().errors;
        if !errors.contains(&msg) {
            errors.push(msg);
        }
    });
}

fn read_all(pipe: Option<impl Read + Send + 'static>) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        let mut buf = Vec::new();
        if let Some(mut p) = pipe {
            let _ = p.read_to_end(&mut buf);
        }
        buf
    })
}

/// Kill the command and anything it started.
fn kill_group(child: &mut Child) {
    kill_tree(child.id());
    let _ = child.kill();
    let _ = child.wait();
}

fn shorten(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

/// Run a command quietly and return its stdout (ANSI colors stripped).
/// Never blocks longer than [`TIMEOUT`]; failures are reported to the
/// surrounding [`within`] call instead of being returned.
pub(crate) fn output<I, S>(cmd: &str, args: I) -> String
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    if cancelled() {
        return String::new();
    }
    let mut command = Command::new(super::program(cmd));
    command.args(args).env("LC_ALL", "C").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    #[cfg(unix)]
    command.process_group(0);
    let spawned = command.spawn();
    let mut child = match spawned {
        Ok(c) => c,
        Err(e) => {
            report(format!("{cmd}: {e}"));
            return String::new();
        }
    };
    track(child.id(), true);
    let out = read_all(child.stdout.take());
    let err = read_all(child.stderr.take());

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {}
            Err(_) => break None,
        }
        if cancelled() || start.elapsed() > TIMEOUT {
            kill_group(&mut child);
            break None;
        }
        thread::sleep(Duration::from_millis(10));
    };
    track(child.id(), false);

    let stdout = super::strip_ansi(&String::from_utf8_lossy(&out.join().unwrap_or_default()));
    let stderr = super::strip_ansi(&String::from_utf8_lossy(&err.join().unwrap_or_default()));
    match status {
        None if cancelled() => {}
        None => report(format!("{cmd} took too long and was stopped")),
        // Many tools exit non-zero for "no results"; only treat it as an
        // error when nothing came out and stderr says something real.
        Some(s) if !s.success() && stdout.trim().is_empty() => {
            if let Some(line) = stderr.lines().map(str::trim).find(|l| !l.is_empty()) {
                let lower = line.to_lowercase();
                if !NOT_ERRORS.iter().any(|n| lower.contains(n)) {
                    report(format!("{cmd}: {}", shorten(line, 100)));
                }
            }
        }
        _ => {}
    }
    stdout
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn captures_stdout() {
        let (out, errors) = within(None, || output("sh", ["-c", "echo hello"]));
        assert_eq!(out.trim(), "hello");
        assert!(errors.is_empty());
    }

    #[cfg(unix)]
    #[test]
    fn reports_real_failures() {
        let (_, errors) = within(None, || output("sh", ["-c", "echo 'error: database locked' >&2; exit 1"]));
        assert_eq!(errors, vec!["sh: error: database locked".to_string()]);
    }

    #[cfg(unix)]
    #[test]
    fn ignores_no_results_and_nonzero_with_output() {
        let (_, errors) = within(None, || output("sh", ["-c", "echo 'No matching snaps' >&2; exit 1"]));
        assert!(errors.is_empty());
        let (out, errors) = within(None, || output("sh", ["-c", "echo result; exit 100"]));
        assert_eq!(out.trim(), "result");
        assert!(errors.is_empty());
    }

    #[test]
    fn missing_command_is_reported() {
        let (out, errors) = within(None, || output("laih-no-such-command", ["x"]));
        assert!(out.is_empty());
        assert_eq!(errors.len(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn cancelled_job_kills_the_command_quickly() {
        let counter = Arc::new(AtomicU64::new(0));
        let job = Job::new(&counter);
        let c = counter.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            c.fetch_add(1, Ordering::SeqCst);
        });
        let start = Instant::now();
        let (_, errors) = within(Some(job), || output("sh", ["-c", "sleep 30"]));
        assert!(start.elapsed() < Duration::from_secs(5));
        assert!(errors.is_empty(), "cancelling is not an error");
    }

    #[cfg(windows)]
    #[test]
    fn windows_captures_stdout_and_reports_failures() {
        let (out, errors) = within(None, || output("cmd", ["/C", "echo hello"]));
        assert_eq!(out.trim(), "hello");
        assert!(errors.is_empty());
        let (_, errors) = within(None, || output("cmd", ["/C", "echo error: locked 1>&2 & exit /b 1"]));
        assert_eq!(errors, vec!["cmd: error: locked".to_string()]);
    }

    #[cfg(windows)]
    #[test]
    fn windows_cancelled_job_kills_the_command_quickly() {
        let counter = Arc::new(AtomicU64::new(0));
        let job = Job::new(&counter);
        let c = counter.clone();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            c.fetch_add(1, Ordering::SeqCst);
        });
        let start = Instant::now();
        // cmd starts ping as a child: the whole tree must go, or the pipe stays open.
        let (_, errors) = within(Some(job), || output("cmd", ["/C", "ping -n 30 127.0.0.1"]));
        assert!(start.elapsed() < Duration::from_secs(10));
        assert!(errors.is_empty(), "cancelling is not an error");
    }

    #[cfg(windows)]
    #[test]
    fn windows_runs_cmd_shims_with_quoted_args() {
        // npm and pipx are .cmd files that pass on %*; a search query must reach
        // them as one quoted argument, never as cmd.exe syntax.
        let dir = std::env::temp_dir().join(format!("laih-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let shim = dir.join("shim.cmd");
        std::fs::write(&shim, "@echo off\r\necho %*\r\n").unwrap();
        let shim = shim.to_string_lossy().into_owned();
        let (out, errors) = within(None, || output(&shim, ["a b&echo injected"]));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(out.trim(), "\"a b&echo injected\"");
    }
}
