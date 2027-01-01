//! Process-tree containment and bounded pipe collection for child processes.
//!
//! Trees are killed on timeout and also after normal completion so a daemon
//! or pipe holder cannot outlive the call. Unix uses a new process group (a
//! descendant that calls `setsid` can escape it). Windows uses a kill-on-close
//! job object and starts the child suspended until it is assigned and resumed.
//! The platform modules hold the only `unsafe` FFI in the MCP server.

use std::io::{self, Read};
use std::process::{Child, Command};
use std::sync::mpsc::{self, Receiver};
use std::{
    thread,
    time::{Duration, Instant},
};

/// Bounded pipe reader. If an escaped process keeps a pipe open after the
/// tree is killed and the caller's grace period expires, this thread stays
/// blocked until the pipe closes; the call itself still returns.
pub fn spawn_reader<R: Read + Send + 'static>(
    mut reader: R,
    cap: usize,
) -> Receiver<(Vec<u8>, bool)> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let mut out = Vec::new();
        let mut buf = [0u8; 4096];
        let mut truncated = false;
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if out.len() < cap {
                        let take = n.min(cap - out.len());
                        out.extend_from_slice(&buf[..take]);
                        if take < n {
                            truncated = true;
                        }
                    } else {
                        truncated = true;
                    }
                }
            }
        }
        let _ = tx.send((out, truncated));
    });
    rx
}

/// Poll `try_wait` for at most ~500 ms so a stuck child cannot block the caller.
fn wait_bounded(child: &mut Child) {
    for _ in 0..100 {
        match child.try_wait() {
            Ok(Some(_)) | Err(_) => return,
            Ok(None) => thread::sleep(Duration::from_millis(5)),
        }
    }
}

pub struct ProcessTree {
    inner: imp::Inner,
}

impl ProcessTree {
    /// Configure `cmd` for containment before it is spawned (may set creation
    /// flags and create an owned OS handle).
    pub fn configure(cmd: &mut Command) -> io::Result<Self> {
        imp::configure(cmd).map(|inner| ProcessTree { inner })
    }

    /// Attach the spawned (still suspended on Windows) child to the container.
    pub fn attach(&mut self, child: &Child) -> io::Result<()> {
        self.inner.attach(child)
    }

    /// Kill the whole tree and reap the child within a bounded wait.
    pub fn terminate(&mut self, child: &mut Child) {
        self.inner.terminate(child);
    }
}

/// Spawn `cmd` inside a contained tree with no pipes, wait at most `timeout` for
/// it to exit, then kill the tree. Returns whether it exited successfully.
/// Used for short capability probes that must not block the caller forever.
pub fn run_contained_status(cmd: &mut Command, timeout: Duration) -> io::Result<bool> {
    let mut tree = ProcessTree::configure(cmd)?;
    let mut child = cmd.spawn()?;
    if let Err(e) = tree.attach(&child) {
        tree.terminate(&mut child);
        return Err(e);
    }
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                tree.terminate(&mut child);
                return Ok(status.success());
            }
            Ok(None) => {}
            Err(e) => {
                tree.terminate(&mut child);
                return Err(e);
            }
        }
        if Instant::now() >= deadline {
            tree.terminate(&mut child);
            return Ok(false);
        }
        thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(unix)]
#[path = "process_guard_unix.rs"]
mod imp;

#[cfg(windows)]
#[path = "process_guard_win.rs"]
mod imp;

#[cfg(not(any(unix, windows)))]
mod imp {
    use std::io;
    use std::process::{Child, Command};

    pub struct Inner;

    pub fn configure(_cmd: &mut Command) -> io::Result<Inner> {
        Ok(Inner)
    }

    impl Inner {
        pub fn attach(&mut self, _child: &Child) -> io::Result<()> {
            Ok(())
        }

        pub fn terminate(&mut self, child: &mut Child) {
            let _ = child.kill();
            super::wait_bounded(child);
        }
    }
}
