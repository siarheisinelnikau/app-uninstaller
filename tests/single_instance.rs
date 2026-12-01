use app_uninstaller::instance::InstanceGuard;
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

#[test]
#[ignore = "fixture entry point invoked by the parent test"]
fn instance_lock_peer() {
    let data = PathBuf::from(std::env::var_os("INSTANCE_TEST_DATA").unwrap());
    let report = PathBuf::from(std::env::var_os("INSTANCE_TEST_REPORT").unwrap());
    let mut pipe = std::io::stdin().lock();
    pipe.read_exact(&mut [0]).unwrap();
    let instance = InstanceGuard::try_acquire(&data).unwrap();
    if let Some(_instance) = instance {
        fs::write(report, "primary").unwrap();
        let _ = pipe.read(&mut [0]).unwrap();
    } else {
        fs::write(report, "secondary").unwrap();
    }
}

struct Peer {
    child: Child,
    report: PathBuf,
}

impl Peer {
    fn new(root: &Path, name: &str) -> Self {
        let report = root.join(name);
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "instance_lock_peer"])
            .env("INSTANCE_TEST_DATA", root.join("profile"))
            .env("INSTANCE_TEST_REPORT", &report)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        Self { child, report }
    }

    fn start(&mut self) {
        self.child.stdin.as_mut().unwrap().write_all(b"1").unwrap();
    }

    fn acquired(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match fs::read_to_string(&self.report).as_deref() {
                Ok("primary") => return true,
                Ok("secondary") => return false,
                _ => {}
            }
            assert!(
                Instant::now() < deadline,
                "Lock peer did not report an outcome"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn close(mut self) {
        drop(self.child.stdin.take());
        assert!(self.child.wait().unwrap().success());
    }

    fn terminate(mut self) {
        self.child.kill().unwrap();
        assert!(!self.child.wait().unwrap().success());
    }
}

impl Drop for Peer {
    fn drop(&mut self) {
        if matches!(self.child.try_wait(), Ok(None)) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

#[test]
fn excludes_competing_processes_and_releases_after_normal_exit_or_termination() {
    let root = tempfile::tempdir().unwrap();
    let mut first = Peer::new(root.path(), "first");
    first.start();
    assert!(first.acquired());
    let mut duplicate = Peer::new(root.path(), "duplicate");
    duplicate.start();
    assert!(!duplicate.acquired());
    duplicate.close();
    first.close();

    let mut left = Peer::new(root.path(), "left");
    let mut right = Peer::new(root.path(), "right");
    left.start();
    right.start();
    let left_won = left.acquired();
    assert_ne!(left_won, right.acquired());
    let (primary, secondary) = if left_won {
        (left, right)
    } else {
        (right, left)
    };
    secondary.close();
    primary.terminate();

    let mut restarted = Peer::new(root.path(), "restarted");
    restarted.start();
    assert!(restarted.acquired());
    restarted.close();
}
