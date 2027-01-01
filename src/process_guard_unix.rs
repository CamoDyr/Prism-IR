//! Unix process-group containment for `ProcessTree`.
//!
//! The child is placed in its own process group (`setpgid` via
//! `CommandExt::process_group`), so killing the negated group id reaches every
//! descendant that stayed in the group. `terminate` consumes the stored group id,
//! so `Drop` never re-signals a reaped (possibly recycled) pgid.
//! Residual risk: a descendant that calls `setsid`/`setpgid` itself leaves the
//! group and is not killed.

use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command};

extern "C" {
    fn kill(pid: i32, signal: i32) -> i32;
}

pub struct Inner {
    pgid: Option<i32>,
}

pub fn configure(cmd: &mut Command) -> io::Result<Inner> {
    cmd.process_group(0);
    Ok(Inner { pgid: None })
}

impl Inner {
    pub fn attach(&mut self, child: &Child) -> io::Result<()> {
        self.pgid = Some(child.id() as i32);
        Ok(())
    }

    pub fn terminate(&mut self, child: &mut Child) {
        // Take the id so `Drop` cannot signal the group a second time after the
        // child has been reaped: a recycled pid/pgid must never be killed.
        if let Some(pgid) = self.pgid.take() {
            // SAFETY: `pgid` is the pid of the child spawned with
            // process_group(0), so it is also that child's process-group id.
            // kill(2) takes two integers and dereferences nothing; a negative
            // pid targets the process group. Failure (e.g. ESRCH) is ignored.
            let _ = unsafe { kill(-pgid, 9) };
        }
        let _ = child.kill();
        super::wait_bounded(child);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        if let Some(pgid) = self.pgid {
            // SAFETY: same process-group invariant as terminate(); this is a
            // best-effort signal with no pointers involved.
            let _ = unsafe { kill(-pgid, 9) };
        }
    }
}
