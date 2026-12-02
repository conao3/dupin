use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use super::*;

struct Churn {
    stop: Arc<AtomicBool>,
    threads: Vec<thread::JoinHandle<()>>,
}

impl Churn {
    fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let threads = Vec::from_fn(4, |_| {
            let stop = stop.clone();
            thread::spawn(move || {
                while !stop.load(Ordering::Relaxed) {
                    drop(UnixStream::pair());
                    drop(io::pipe());
                    drop(std::net::UdpSocket::bind("127.0.0.1:0"));
                }
            })
        });
        Self { stop, threads }
    }
}

impl Drop for Churn {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        for thread in self.threads.drain(..) {
            thread.join().unwrap();
        }
    }
}

fn table(listing: &[u8]) -> Vec<(RawFd, char)> {
    String::from_utf8_lossy(listing)
        .lines()
        .filter_map(|line| {
            #[cfg(target_os = "linux")]
            let (line, target) = line.split_once(" -> ")?;
            #[cfg(target_os = "linux")]
            let kind = if target.starts_with("pipe:[") {
                'p'
            } else if target.starts_with("/proc/") && target.ends_with("/fd") {
                'd'
            } else {
                'f'
            };
            #[cfg(target_os = "macos")]
            let kind = line.chars().next()?;
            let fd = line.split_whitespace().last()?.parse().ok()?;
            Some((fd, kind))
        })
        .collect()
}

fn unexpected(table: &[(RawFd, char)], mapped: &[RawFd]) -> Vec<(RawFd, char)> {
    table
        .iter()
        .copied()
        .filter(|&(fd, kind)| fd > libc::STDERR_FILENO && !mapped.contains(&fd) && kind != 'd')
        .collect()
}

const ROUNDS: usize = 300;

#[test]
fn a_child_holds_only_the_descriptors_it_is_given_while_others_are_opened() {
    let churn = Churn::start();
    for _ in 0..ROUNDS {
        let (reader, _writer) = io::pipe().unwrap();
        let output = Command::new("ls")
            .args(["-l", "/dev/fd/"])
            .fd(3, reader)
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let table = table(&output.stdout);
        assert_eq!(
            table.iter().find(|&&(fd, _)| fd == 3),
            Some(&(3, 'p')),
            "{table:?}"
        );
        let leaked = unexpected(&table, &[3]);
        assert!(leaked.is_empty(), "the child inherited {leaked:?}");
    }
    drop(churn);
}

#[test]
#[cfg(target_os = "linux")]
fn closed_descriptor_ranges_leave_only_the_requested_target() {
    let (reader, _writer) = io::pipe().unwrap();
    // SAFETY: reader remains open, and each successful fcntl returns a new descriptor.
    let gap = unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_DUPFD, 10) };
    assert!(gap >= 10);
    let target = gap + 1;
    // SAFETY: reader remains open for fcntl.
    let high = unsafe { libc::fcntl(reader.as_raw_fd(), libc::F_DUPFD, target + 1) };
    assert!(high > target);
    // SAFETY: Both descriptors were just opened and have no owner.
    let (gap, high) = unsafe { (OwnedFd::from_raw_fd(gap), OwnedFd::from_raw_fd(high)) };
    let output = Command::new("ls")
        .args(["-l", "/dev/fd/"])
        .fd(target, reader)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let opened = table(&output.stdout);
    assert!(opened.contains(&(target, 'p')));
    assert!(unexpected(&opened, &[target]).is_empty(), "{opened:?}");
    drop((gap, high));
}

#[test]
#[cfg(target_os = "macos")]
#[expect(clippy::disallowed_types, reason = "shows the leak std's children have")]
fn a_std_child_inherits_descriptors_opened_meanwhile() {
    let churn = Churn::start();
    let leaked = (0..ROUNDS * 10).any(|_| {
        let output = std::process::Command::new("ls")
            .args(["-l", "/dev/fd/"])
            .output()
            .unwrap();
        !unexpected(&table(&output.stdout), &[]).is_empty()
    });
    drop(churn);
    assert!(leaked, "no descriptor leaked into std's children");
}

#[test]
fn output_captures_both_streams_without_stalling_on_either() {
    let output = Command::new("/bin/sh")
        .args([
            "-c",
            "head -c 200000 /dev/zero; head -c 300000 /dev/zero >&2; exit 3",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!((output.stdout.len(), output.stderr.len()), (200_000, 300_000));
}

#[test]
fn input_reaches_a_piped_stdin_and_closes_on_wait() {
    let mut child = Command::new("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"hello").unwrap();
    let mut echoed = String::new();
    child.stdout.take().unwrap().read_to_string(&mut echoed).unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(echoed, "hello");
}

#[test]
fn the_environment_and_directory_are_the_commands() {
    let dir = std::env::temp_dir().canonicalize().unwrap();
    let env = Command::new("env");
    let env_path = env.resolve(&env.environment()).unwrap();
    let output = Command::new("/bin/sh")
        .args(["-c", r#"pwd; exec "$1""#, "sh"])
        .arg(OsStr::from_bytes(env_path.as_bytes()))
        .env_clear()
        .env("ONLY", "this")
        .current_dir(&dir)
        .output()
        .unwrap();
    let printed = String::from_utf8(output.stdout).unwrap();
    let mut lines = printed.lines();
    assert_eq!(lines.next().map(Path::new), Some(dir.as_path()));
    let shell_own = ["PWD=", "SHLVL=", "_="];
    let variables: Vec<_> = lines
        .filter(|line| !shell_own.iter().any(|own| line.starts_with(own)))
        .collect();
    assert_eq!(variables, ["ONLY=this"]);

    let inherited = Command::new("/bin/sh")
        .args(["-c", "printf %s \"$PATH|${HOME+set}\""])
        .env_remove("HOME")
        .output()
        .unwrap();
    let path = std::env::var("PATH").unwrap_or_default();
    assert_eq!(String::from_utf8(inherited.stdout).unwrap(), format!("{path}|"));
}

#[test]
fn a_bare_name_is_found_on_the_path_the_child_gets() {
    let mut command = Command::new("true");
    #[cfg(target_os = "linux")]
    let test_path = std::env::var_os("PATH").unwrap();
    command.env_clear();
    #[cfg(target_os = "linux")]
    command.env("PATH", test_path);
    let output = command.output().unwrap();
    assert!(output.status.success());
    let error = Command::new("true")
        .env("PATH", "/var/empty")
        .output()
        .unwrap_err();
    assert_eq!(error.raw_os_error(), Some(libc::ENOENT));
    assert_eq!(
        Command::new("/nonexistent/program")
            .spawn()
            .unwrap_err()
            .raw_os_error(),
        Some(libc::ENOENT)
    );
}

#[test]
fn a_new_process_group_is_led_by_the_child() {
    let mut child = Command::new("sleep").arg("30").process_group(0).spawn().unwrap();
    let pid = child.id() as libc::pid_t;
    // SAFETY: getpgid only reads the group of a child that isn't reaped yet.
    assert_eq!(unsafe { libc::getpgid(pid) }, pid);
    // SAFETY: the group was just created and is led by the unreaped child.
    assert_eq!(unsafe { libc::killpg(pid, libc::SIGKILL) }, 0);
    let status = child.wait().unwrap();
    assert_eq!(status.signal(), Some(libc::SIGKILL));
}

#[test]
fn try_wait_and_kill_follow_std() {
    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    assert_eq!(child.try_wait().unwrap(), None);
    child.kill().unwrap();
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        assert!(started.elapsed() < Duration::from_secs(5));
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(status.signal(), Some(libc::SIGKILL));
    assert_eq!(child.wait().unwrap(), status);
    child.kill().unwrap();
}

#[test]
fn the_child_starts_with_no_blocked_signals_and_the_default_sigpipe() {
    // SAFETY: blocks SIGUSR1 on this test's own thread only, which exits with the test.
    unsafe {
        let mut set = MaybeUninit::uninit();
        libc::sigemptyset(set.as_mut_ptr());
        libc::sigaddset(set.as_mut_ptr(), libc::SIGUSR1);
        libc::pthread_sigmask(libc::SIG_BLOCK, set.as_ptr(), ptr::null_mut());
    }
    let output = Command::new("/bin/sh")
        .args(["-c", "kill -USR1 $$; sleep 1"])
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGUSR1));
    let output = Command::new("/bin/sh")
        .args(["-c", "kill -PIPE $$; sleep 1"])
        .output()
        .unwrap();
    assert_eq!(output.status.signal(), Some(libc::SIGPIPE));
}
