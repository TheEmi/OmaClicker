//! autoclick: a Wayland-friendly autoclicker.
//!
//! One clicker runs at a time. It holds a write lock (fcntl) on
//! $XDG_RUNTIME_DIR/autoclick/lock while it runs and publishes what it is doing
//! to $XDG_RUNTIME_DIR/autoclick/state.json, which the Quickshell widget watches.
//! `stop` asks the kernel which process holds that lock and signals exactly it,
//! never a pid read from a file.

mod bind;
mod fsutil;
mod icon;
mod uinput;

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Command, ExitCode, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::sleep;
use std::time::{Duration, Instant};

use uinput::{Button, VirtualMouse};

const USAGE: &str = "\
autoclick - autoclicker for Wayland (uses /dev/uinput)

USAGE:
  autoclick start  [OPTIONS]   start clicking in the background
  autoclick toggle [OPTIONS]   stop if running, otherwise start
  autoclick stop               stop the running clicker
  autoclick status             print the state as JSON
  autoclick run    [OPTIONS]   click in the foreground (Ctrl+C stops)
  autoclick bind [--force] [<hotkey>]
                               show or set the start/stop hotkey,
                               e.g. \"SUPER + ALT + C\", or \"none\" to remove it
                               (the same combo + SHIFT launches the app); a combo
                               that's already in use needs --force to take over
  autoclick open               launch the app: icon on the bar, settings card open
  autoclick quit               stop clicking and take the icon off the bar
  autoclick icon [--size <px>] redraw the launcher icon, pixel-snapped at <px>

OPTIONS:
  -i, --interval <ms>   time between clicks          [default: 100]
  -b, --button <name>   left | right | middle        [default: left]
  -d, --delay <ms>      wait before the first click  [default: 3000]
  -n, --count <n>       stop after n clicks, 0 = never [default: 0]
";

static STOP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(_: libc::c_int) {
    STOP.store(true, Ordering::SeqCst);
}

#[derive(Clone, Debug)]
struct Config {
    interval_ms: u64,
    button: Button,
    delay_ms: u64,
    count: u64,
}

impl Default for Config {
    fn default() -> Self {
        Self { interval_ms: 100, button: Button::Left, delay_ms: 3000, count: 0 }
    }
}

impl Config {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut c = Config::default();
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let mut value = |name: &str| it.next().cloned().ok_or(format!("{name} needs a value"));
            let num = |name: &str, v: String| v.parse::<u64>().map_err(|_| format!("{name}: '{v}' is not a number"));
            match flag.as_str() {
                "-i" | "--interval" => c.interval_ms = num("--interval", value("--interval")?)?,
                "-d" | "--delay" => c.delay_ms = num("--delay", value("--delay")?)?,
                "-n" | "--count" => c.count = num("--count", value("--count")?)?,
                "-b" | "--button" => {
                    let v = value("--button")?;
                    c.button = Button::parse(&v).ok_or(format!("unknown button '{v}'"))?;
                }
                other => return Err(format!("unknown option '{other}'")),
            }
        }
        if c.interval_ms == 0 {
            return Err("--interval must be at least 1 ms".into());
        }
        c.delay_ms = c.delay_ms.min(600_000);
        Ok(c)
    }

    fn to_args(&self) -> Vec<String> {
        vec![
            "--interval".into(),
            self.interval_ms.to_string(),
            "--button".into(),
            self.button.name().into(),
            "--delay".into(),
            self.delay_ms.to_string(),
            "--count".into(),
            self.count.to_string(),
        ]
    }
}

// ---------------------------------------------------------------- state ----

fn runtime_dir() -> PathBuf {
    // Never a shared /tmp fallback: the lock and state must be this user's alone.
    let Some(base) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) else {
        eprintln!("autoclick: XDG_RUNTIME_DIR is not set; run it from your desktop session");
        std::process::exit(1);
    };
    match fsutil::private_dir(PathBuf::from(base).join("autoclick")) {
        Ok(dir) => dir,
        Err(e) => {
            eprintln!("autoclick: {e}");
            std::process::exit(1);
        }
    }
}

fn state_path() -> PathBuf {
    runtime_dir().join("state.json")
}

fn json_str(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

struct State<'a> {
    running: bool,
    phase: &'a str, // "idle" | "waiting" | "clicking"
    pid: u32,
    config: &'a Config,
    clicks: u64,
    error: &'a str,
}

impl State<'_> {
    fn write(&self) {
        let json = format!(
            "{{\"running\":{},\"phase\":{},\"pid\":{},\"button\":{},\"interval_ms\":{},\"delay_ms\":{},\"count\":{},\"clicks\":{},\"error\":{}}}\n",
            self.running,
            json_str(self.phase),
            self.pid,
            json_str(self.config.button.name()),
            self.config.interval_ms,
            self.config.delay_ms,
            self.config.count,
            self.clicks,
            json_str(self.error),
        );
        // Write-then-rename so a reader never sees half a file.
        let _ = fsutil::atomic_write(&state_path(), json.as_bytes(), 0o600);
    }
}

fn read_state() -> String {
    fs::read_to_string(state_path()).unwrap_or_default()
}

fn state_field<'a>(json: &'a str, key: &str) -> Option<&'a str> {
    let needle = format!("\"{key}\":");
    let start = json.find(&needle)? + needle.len();
    let rest = &json[start..];
    let end = rest.find([',', '}']).unwrap_or(rest.len());
    Some(rest[..end].trim())
}

// ----------------------------------------------------------------- lock ----

fn open_lock() -> io::Result<File> {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(runtime_dir().join("lock"))
}

/// A write lock over the whole file.
fn whole_file_lock() -> libc::flock {
    let mut fl: libc::flock = unsafe { std::mem::zeroed() };
    fl.l_type = libc::F_WRLCK as _;
    fl.l_whence = libc::SEEK_SET as _;
    fl
}

/// Take the run lock, or None if another clicker holds it. A POSIX record lock,
/// so the kernel can tell others which process holds it.
fn try_lock() -> io::Result<Option<File>> {
    let f = open_lock()?;
    let mut fl = whole_file_lock();
    if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_SETLK, &mut fl) } == 0 {
        return Ok(Some(f));
    }
    let e = io::Error::last_os_error();
    match e.raw_os_error() {
        Some(libc::EACCES) | Some(libc::EAGAIN) => Ok(None),
        _ => Err(e),
    }
}

/// The pid of the process that holds the run lock, as the kernel reports it:
/// a current clicker's POSIX lock, or the flock a clicker from 1.0.0 holds.
fn lock_holder() -> Option<libc::pid_t> {
    posix_holder().or_else(legacy_holder)
}

fn posix_holder() -> Option<libc::pid_t> {
    let f = open_lock().ok()?;
    let mut fl = whole_file_lock();
    if unsafe { libc::fcntl(f.as_raw_fd(), libc::F_GETLK, &mut fl) } != 0 {
        return None;
    }
    (fl.l_type != libc::F_UNLCK as libc::c_short && fl.l_pid > 1).then_some(fl.l_pid)
}

fn is_running() -> bool {
    lock_holder().is_some()
}

/// Migration guard. Autoclick 1.0.0 held its run lock with flock(2), which on
/// Linux is independent of POSIX record locks, so F_GETLK can't see it. The
/// kernel still lists every flock in /proc/locks with the holder's pid and the
/// locked file's device and inode; match ours there. Only stat()s the lock
/// file: opening and closing it here would drop a POSIX lock this process holds.
fn legacy_holder() -> Option<libc::pid_t> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::metadata(runtime_dir().join("lock")).ok()?;
    let (major, minor) = (libc::major(meta.dev()), libc::minor(meta.dev()));
    let ours = format!("{major:02x}:{minor:02x}:{}", meta.ino());
    let locks = fs::read_to_string("/proc/locks").ok()?;
    locks.lines().find_map(|line| {
        // "1: FLOCK  ADVISORY  WRITE 1234 00:1f:7140455 0 EOF"
        let f: Vec<&str> = line.split_whitespace().collect();
        let (kind, pid, file) = (*f.get(1)?, *f.get(4)?, *f.get(5)?);
        (kind == "FLOCK" && file == ours).then(|| pid.parse::<libc::pid_t>().ok()).flatten().filter(|p| *p > 1)
    })
}

// --------------------------------------------------------------- runner ----

fn sleep_until(deadline: Instant) {
    loop {
        if STOP.load(Ordering::Relaxed) {
            return;
        }
        let now = Instant::now();
        if now >= deadline {
            return;
        }
        sleep((deadline - now).min(Duration::from_millis(25)));
    }
}

fn run(config: Config) -> ExitCode {
    let _lock = match try_lock() {
        // A clicker from 1.0.0 doesn't show up as a POSIX lock; don't click alongside it.
        Ok(Some(_)) if legacy_holder().is_some() => {
            eprintln!("autoclick: an older clicker is still running; stop it first (autoclick stop)");
            return ExitCode::from(2);
        }
        Ok(Some(f)) => f,
        Ok(None) => {
            eprintln!("autoclick: already running");
            return ExitCode::from(2);
        }
        Err(e) => {
            eprintln!("autoclick: cannot take lock: {e}");
            return ExitCode::FAILURE;
        }
    };

    unsafe {
        for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
            libc::signal(sig, on_signal as *const () as libc::sighandler_t);
        }
    }

    let pid = std::process::id();
    let mut state = State { running: true, phase: "waiting", pid, config: &config, clicks: 0, error: "" };

    let mouse = match VirtualMouse::new() {
        Ok(m) => m,
        Err(e) => {
            let msg = e.to_string();
            eprintln!("autoclick: {msg}");
            State { running: false, phase: "idle", error: &msg, ..state }.write();
            return ExitCode::FAILURE;
        }
    };
    state.write();

    // The compositor needs a moment to adopt the new device before it reacts to it.
    let start = Instant::now();
    sleep_until(start + Duration::from_millis(config.delay_ms.max(250)));

    state.phase = "clicking";
    state.write();

    let interval = Duration::from_millis(config.interval_ms);
    // Hold each press briefly (some apps ignore zero-length clicks) but never
    // longer than half the interval.
    let hold = (interval / 2).min(Duration::from_millis(8));
    let report_every = Duration::from_millis(200);
    let mut last_report = Instant::now();
    let mut next = Instant::now();
    let mut error = String::new();

    while !STOP.load(Ordering::Relaxed) && (config.count == 0 || state.clicks < config.count) {
        if let Err(e) = mouse.click(config.button, hold) {
            error = format!("write to uinput failed: {e}");
            break;
        }
        state.clicks += 1;

        if last_report.elapsed() >= report_every {
            state.write();
            last_report = Instant::now();
        }

        next += interval;
        let now = Instant::now();
        if next < now {
            next = now; // fell behind: carry on, don't burst to catch up
        }
        sleep_until(next);
    }

    mouse.release_all();
    drop(mouse);
    State { running: false, phase: "idle", error: &error, ..state }.write();
    if error.is_empty() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}

// ------------------------------------------------------------- commands ----

fn start(config: Config) -> ExitCode {
    if is_running() {
        println!("autoclick: already running");
        return ExitCode::SUCCESS;
    }
    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("autoclick: cannot find own executable: {e}");
            return ExitCode::FAILURE;
        }
    };
    let mut child = match Command::new(exe)
        .arg("run")
        .args(config.to_args())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
    {
        Ok(c) => c,
        Err(e) => {
            eprintln!("autoclick: cannot start: {e}");
            return ExitCode::FAILURE;
        }
    };

    // Wait until the clicker holds the lock, or report why it died.
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            let state = read_state();
            let err = state_field(&state, "error").unwrap_or("\"\"");
            eprintln!("autoclick: clicker exited ({status}): {err}");
            return ExitCode::FAILURE;
        }
        if is_running() {
            println!(
                "autoclick: started ({} click every {} ms, first in {} ms)",
                config.button.name(),
                config.interval_ms,
                config.delay_ms
            );
            return ExitCode::SUCCESS;
        }
        sleep(Duration::from_millis(20));
    }
    eprintln!("autoclick: clicker did not come up");
    ExitCode::FAILURE
}

/// A pidfd for the clicker that holds the lock. The holder is looked up again
/// after the pidfd is open, so the pidfd can't belong to a process that took
/// over a recycled pid in between; signals sent through it go to that process
/// or nowhere.
fn clicker_pidfd() -> Option<(libc::pid_t, OwnedFd)> {
    for _ in 0..3 {
        let pid = lock_holder()?;
        let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
        if fd < 0 {
            continue; // it just exited; look again
        }
        let fd = unsafe { OwnedFd::from_raw_fd(fd as libc::c_int) };
        if lock_holder() == Some(pid) {
            return Some((pid, fd));
        }
    }
    None
}

fn send(fd: &OwnedFd, sig: libc::c_int) {
    unsafe {
        libc::syscall(libc::SYS_pidfd_send_signal, fd.as_raw_fd(), sig, std::ptr::null::<libc::siginfo_t>(), 0);
    }
}

fn wait_stopped(within: Duration) -> bool {
    let deadline = Instant::now() + within;
    while Instant::now() < deadline {
        if !is_running() {
            return true;
        }
        sleep(Duration::from_millis(20));
    }
    !is_running()
}

fn stop() -> ExitCode {
    let Some((pid, fd)) = clicker_pidfd() else {
        if is_running() {
            eprintln!("autoclick: cannot reach the running clicker");
            return ExitCode::FAILURE;
        }
        println!("autoclick: not running");
        repair_state();
        return ExitCode::SUCCESS;
    };
    send(&fd, libc::SIGTERM);
    if wait_stopped(Duration::from_secs(2)) {
        println!("autoclick: stopped");
        repair_state();
        return ExitCode::SUCCESS;
    }
    eprintln!("autoclick: clicker did not stop, sending SIGKILL");
    send(&fd, libc::SIGKILL);
    if wait_stopped(Duration::from_secs(1)) {
        repair_state();
        return ExitCode::SUCCESS;
    }
    eprintln!("autoclick: clicker (pid {pid}) is still running");
    ExitCode::FAILURE
}

/// If the state file says running but nothing holds the lock (the clicker was
/// killed outright), rewrite it so the widget stops showing a ghost.
fn repair_state() {
    let state = read_state();
    if !is_running() && (state.is_empty() || state_field(&state, "running") == Some("true")) {
        let config = Config::default();
        let clicks = state_field(&state, "clicks").and_then(|v| v.parse().ok()).unwrap_or(0);
        State { running: false, phase: "idle", pid: 0, config: &config, clicks, error: "" }.write();
    }
}

fn status() -> ExitCode {
    repair_state();
    if !app_path().exists() {
        write_app(false);
    }
    print!("{}", read_state());
    let _ = io::stdout().flush();
    ExitCode::SUCCESS
}

// ------------------------------------------------------------------ app ----
// The bar widget is the app: it shows only while app.json says open.

fn app_path() -> PathBuf {
    runtime_dir().join("app.json")
}

fn write_app(open: bool) {
    let _ = fsutil::atomic_write(&app_path(), format!("{{\"open\":{open}}}\n").as_bytes(), 0o600);
}

fn app_open() -> ExitCode {
    write_app(true);
    // Give the widget a moment to appear, then open its card.
    sleep(Duration::from_millis(150));
    match Command::new("omarchy-shell").args(["armable.autoclick", "open"]).output() {
        Ok(o) if o.status.success() && !String::from_utf8_lossy(&o.stdout).contains("not found") => ExitCode::SUCCESS,
        _ => {
            eprintln!("autoclick: the widget isn't on the bar; add it with: omarchy bar put armable.autoclick");
            ExitCode::FAILURE
        }
    }
}

fn app_quit() -> ExitCode {
    let code = stop();
    write_app(false);
    code
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = args.first() else {
        print!("{USAGE}");
        return ExitCode::SUCCESS;
    };
    let rest = &args[1..];
    let config = || {
        Config::parse(rest).map_err(|e| {
            eprintln!("autoclick: {e}\n\n{USAGE}");
            ExitCode::from(64)
        })
    };
    match cmd.as_str() {
        "start" => config().map_or_else(|c| c, start),
        "run" => config().map_or_else(|c| c, run),
        "toggle" => match config() {
            Err(c) => c,
            Ok(c) => {
                if is_running() { stop() } else { start(c) }
            }
        },
        "stop" => stop(),
        "open" => app_open(),
        "icon" => icon::command(rest),
        "quit" => app_quit(),
        "bind" => bind::command(rest),
        "status" => status(),
        "-V" | "--version" | "version" => {
            println!("autoclick {}", env!("CARGO_PKG_VERSION"));
            ExitCode::SUCCESS
        }
        "-h" | "--help" | "help" => {
            print!("{USAGE}");
            ExitCode::SUCCESS
        }
        other => {
            eprintln!("autoclick: unknown command '{other}'\n\n{USAGE}");
            ExitCode::from(64)
        }
    }
}
