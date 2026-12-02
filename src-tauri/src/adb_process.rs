use std::env;
use std::io::{self, Read, Write};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

const DEFAULT_ADB_PORT: u16 = 5037;
const TCP_CONNECT_TIMEOUT: Duration = Duration::from_millis(250);
const TCP_IO_TIMEOUT: Duration = Duration::from_millis(500);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const GRACEFUL_STOP_TIMEOUT: Duration = Duration::from_millis(400);
const FORCE_STOP_TIMEOUT: Duration = Duration::from_millis(1500);

/// Returns true when an existing ADB server responds on localhost or an `adb`
/// process is running on the system.
pub(crate) fn is_adb_running() -> bool {
    let port = adb_server_port();
    is_adb_server_running(port) || has_adb_process()
}

/// Stops any running ADB server or `adb` process.
///
/// Sends a brief graceful ADB `host:kill` request over TCP first, then hard-kills
/// any remaining exact-name `adb` process with `SIGKILL` (`killall -9` / `pkill -9`)
/// since hung `adb` servers frequently ignore graceful shutdown and `SIGTERM`.
pub(crate) fn kill_adb_processes() -> Result<(), String> {
    let port = adb_server_port();
    kill_adb_with(
        || send_host_kill_on_port(port),
        || is_adb_server_running(port),
        has_adb_process,
        force_kill_adb_processes,
        GRACEFUL_STOP_TIMEOUT,
    )
}

fn kill_adb_with(
    mut send_server_kill: impl FnMut() -> bool,
    mut is_server_running: impl FnMut() -> bool,
    mut has_process: impl FnMut() -> bool,
    mut force_kill_processes: impl FnMut(&mut dyn FnMut() -> bool),
    graceful_timeout: Duration,
) -> Result<(), String> {
    if send_server_kill()
        && wait_until_stopped(graceful_timeout, || is_server_running() || has_process())
    {
        return Ok(());
    }

    if is_server_running() || has_process() {
        let mut is_any_running = || is_server_running() || has_process();
        force_kill_processes(&mut is_any_running);
    }

    if is_server_running() || has_process() {
        return Err(
            "Could not kill the existing adb process. Close the app using it (such as Android Studio) or run pkill -9 adb in Terminal."
                .into(),
        );
    }

    Ok(())
}

fn send_host_kill_on_port(port: u16) -> bool {
    let mut sent = false;
    for addr in adb_server_addrs(port) {
        if probe_adb_server_addr(addr) && send_host_kill(addr) {
            sent = true;
        }
    }
    sent
}

fn adb_server_port() -> u16 {
    parse_adb_server_port(env::var("ANDROID_ADB_SERVER_PORT").ok().as_deref())
}

fn parse_adb_server_port(value: Option<&str>) -> u16 {
    value
        .and_then(|text| text.trim().parse::<u16>().ok())
        .filter(|&port| port != 0)
        .unwrap_or(DEFAULT_ADB_PORT)
}

fn adb_server_addrs(port: u16) -> [SocketAddr; 2] {
    [
        SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), port),
        SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port),
    ]
}

fn is_adb_server_running(port: u16) -> bool {
    adb_server_addrs(port)
        .into_iter()
        .any(probe_adb_server_addr)
}

/// Verifies that an ADB server is listening at `addr` by querying `host:version`.
fn probe_adb_server_addr(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, TCP_CONNECT_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(TCP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(TCP_IO_TIMEOUT));
    probe_adb_stream(&mut stream)
}

fn probe_adb_stream(stream: &mut (impl Read + Write)) -> bool {
    if stream.write_all(b"000chost:version").is_err() {
        return false;
    }

    let mut header = [0u8; 8];
    if stream.read_exact(&mut header).is_err() {
        return false;
    }

    &header[..4] == b"OKAY" && header[4..].iter().all(u8::is_ascii_hexdigit)
}

/// Sends `host:kill` to a confirmed ADB server at `addr`.
fn send_host_kill(addr: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect_timeout(&addr, TCP_CONNECT_TIMEOUT) else {
        return false;
    };
    let _ = stream.set_read_timeout(Some(TCP_IO_TIMEOUT));
    let _ = stream.set_write_timeout(Some(TCP_IO_TIMEOUT));
    send_host_kill_stream(&mut stream)
}

fn send_host_kill_stream(stream: &mut (impl Read + Write)) -> bool {
    if stream.write_all(b"0009host:kill").is_err() {
        return false;
    }

    let mut status = [0u8; 4];
    match stream.read_exact(&mut status) {
        Ok(()) => &status == b"OKAY",
        Err(err)
            if matches!(
                err.kind(),
                io::ErrorKind::UnexpectedEof
                    | io::ErrorKind::ConnectionReset
                    | io::ErrorKind::BrokenPipe
            ) =>
        {
            true
        }
        Err(_) => false,
    }
}

fn wait_until_stopped(timeout: Duration, mut is_running: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + timeout;
    loop {
        if !is_running() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL_INTERVAL);
    }
}

#[cfg(unix)]
fn run_unix_tool(name: &str, fallback_path: &str, args: &[&str]) -> io::Result<std::process::Output> {
    match Command::new(name).args(args).output() {
        Err(err) if err.kind() == io::ErrorKind::NotFound => {
            Command::new(fallback_path).args(args).output()
        }
        other => other,
    }
}

#[cfg(target_os = "macos")]
fn has_adb_process() -> bool {
    let via_killall = run_unix_tool("killall", "/usr/bin/killall", &["-0", "adb"])
        .map(|output| output.status.success())
        .unwrap_or(false);
    if via_killall {
        return true;
    }

    run_unix_tool("pgrep", "/usr/bin/pgrep", &["-x", "adb"])
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn has_adb_process() -> bool {
    run_unix_tool("pgrep", "/usr/bin/pgrep", &["-x", "adb"])
        .map(|output| output.status.success())
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn force_kill_adb_processes(is_any_running: &mut dyn FnMut() -> bool) {
    // Prefer `killall -9` (uses sysctl directly without sysmond), and also run
    // `pkill -9 -x adb` if `killall` didn't stop everything.
    let killed = run_unix_tool("killall", "/usr/bin/killall", &["-9", "adb"])
        .map(|output| output.status.success())
        .unwrap_or(false);
    if killed && wait_until_stopped(FORCE_STOP_TIMEOUT, &mut *is_any_running) {
        return;
    }
    let _ = run_unix_tool("pkill", "/usr/bin/pkill", &["-9", "-x", "adb"]);
    let _ = wait_until_stopped(FORCE_STOP_TIMEOUT, is_any_running);
}

#[cfg(all(unix, not(target_os = "macos")))]
fn force_kill_adb_processes(is_any_running: &mut dyn FnMut() -> bool) {
    let _ = run_unix_tool("pkill", "/usr/bin/pkill", &["-9", "-x", "adb"]);
    let _ = wait_until_stopped(FORCE_STOP_TIMEOUT, is_any_running);
}

#[cfg(windows)]
fn has_adb_process() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    match Command::new("tasklist")
        .args(["/FI", "IMAGENAME eq adb.exe", "/FO", "CSV", "/NH"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
    {
        Ok(output) if output.status.success() => {
            let stdout = String::from_utf8_lossy(&output.stdout);
            stdout.lines().any(|line| {
                line.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("\"adb.exe\",")
            })
        }
        _ => false,
    }
}

#[cfg(windows)]
fn force_kill_adb_processes(is_any_running: &mut dyn FnMut() -> bool) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let _ = Command::new("taskkill")
        .args(["/IM", "adb.exe", "/F"])
        .creation_flags(CREATE_NO_WINDOW)
        .status();
    let _ = wait_until_stopped(FORCE_STOP_TIMEOUT, is_any_running);
}

#[cfg(not(any(unix, windows)))]
fn has_adb_process() -> bool {
    false
}

#[cfg(not(any(unix, windows)))]
fn force_kill_adb_processes(_is_any_running: &mut dyn FnMut() -> bool) {}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    struct MockStream {
        written: Vec<u8>,
        response: io::Cursor<Vec<u8>>,
        read_error: Option<io::ErrorKind>,
    }

    impl MockStream {
        fn with_response(bytes: &[u8]) -> Self {
            Self {
                written: Vec::new(),
                response: io::Cursor::new(bytes.to_vec()),
                read_error: None,
            }
        }

        fn with_read_error(kind: io::ErrorKind) -> Self {
            Self {
                written: Vec::new(),
                response: io::Cursor::new(Vec::new()),
                read_error: Some(kind),
            }
        }
    }

    impl Read for MockStream {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if let Some(kind) = self.read_error {
                return Err(io::Error::new(kind, "mock error"));
            }
            self.response.read(buf)
        }
    }

    impl Write for MockStream {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.written.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn parses_adb_server_port_with_default_fallback() {
        assert_eq!(parse_adb_server_port(None), DEFAULT_ADB_PORT);
        assert_eq!(parse_adb_server_port(Some("")), DEFAULT_ADB_PORT);
        assert_eq!(parse_adb_server_port(Some("0")), DEFAULT_ADB_PORT);
        assert_eq!(parse_adb_server_port(Some("invalid")), DEFAULT_ADB_PORT);
        assert_eq!(parse_adb_server_port(Some(" 5038 ")), 5038);
    }

    #[test]
    fn probes_adb_version_and_rejects_non_adb_responses() {
        let mut ok = MockStream::with_response(b"OKAY00040029");
        assert!(probe_adb_stream(&mut ok));
        assert_eq!(ok.written, b"000chost:version");

        let mut http = MockStream::with_response(b"HTTP/1.1 400 Bad Request");
        assert!(!probe_adb_stream(&mut http));

        let mut fail = MockStream::with_response(b"FAIL0004nope");
        assert!(!probe_adb_stream(&mut fail));

        let mut bad_len = MockStream::with_response(b"OKAYzzzz");
        assert!(!probe_adb_stream(&mut bad_len));

        let mut short = MockStream::with_response(b"OKAY");
        assert!(!probe_adb_stream(&mut short));
    }

    #[test]
    fn sends_host_kill_and_accepts_okay_or_disconnect() {
        let mut ok = MockStream::with_response(b"OKAY");
        assert!(send_host_kill_stream(&mut ok));
        assert_eq!(ok.written, b"0009host:kill");

        let mut eof = MockStream::with_response(b"");
        assert!(send_host_kill_stream(&mut eof));

        let mut reset = MockStream::with_read_error(io::ErrorKind::ConnectionReset);
        assert!(send_host_kill_stream(&mut reset));

        let mut fail = MockStream::with_response(b"FAIL");
        assert!(!send_host_kill_stream(&mut fail));
    }

    #[test]
    fn kill_prefers_graceful_server_shutdown() {
        let running = Cell::new(true);
        let force_killed = Cell::new(false);

        let result = kill_adb_with(
            || {
                running.set(false);
                true
            },
            || running.get(),
            || running.get(),
            |_| force_killed.set(true),
            Duration::from_millis(100),
        );

        assert!(result.is_ok());
        assert!(!force_killed.get());
    }

    #[test]
    fn kill_hard_kills_when_graceful_shutdown_does_not_stop_adb() {
        let running = Cell::new(true);
        let force_killed = Cell::new(false);

        let result = kill_adb_with(
            || true,
            || running.get(),
            || running.get(),
            |_| {
                force_killed.set(true);
                running.set(false);
            },
            Duration::from_millis(10),
        );

        assert!(result.is_ok());
        assert!(force_killed.get());
    }

    #[test]
    fn kill_hard_kills_when_host_kill_is_unavailable() {
        let process_running = Cell::new(true);
        let force_killed = Cell::new(false);

        let result = kill_adb_with(
            || false,
            || false,
            || process_running.get(),
            |_| {
                force_killed.set(true);
                process_running.set(false);
            },
            Duration::from_millis(100),
        );

        assert!(result.is_ok());
        assert!(force_killed.get());
    }

    #[test]
    fn kill_returns_an_error_if_adb_stays_running() {
        let result = kill_adb_with(
            || false,
            || false,
            || true,
            |_| {},
            Duration::from_millis(10),
        );

        assert!(result.is_err());
    }

    #[test]
    fn wait_until_stopped_succeeds_once_predicate_clears() {
        let mut checks = 0;
        let stopped = wait_until_stopped(Duration::from_millis(500), || {
            checks += 1;
            checks < 3
        });
        assert!(stopped);
        assert_eq!(checks, 3);
    }
}
