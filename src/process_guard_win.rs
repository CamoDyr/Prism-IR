//! Windows job-object containment for `ProcessTree`.
//!
//! The child is created suspended (`CREATE_SUSPENDED`), assigned to a job
//! object configured with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`, and only then
//! resumed, so it cannot spawn descendants before it is contained. Closing the
//! job handle kills every process in the job. Residual risk: if assignment
//! fails after spawn (for example because the current process cannot nest
//! jobs), the child is terminated and the call returns a spawned-but-denied
//! outcome instead of running it uncontained.

use std::ffi::c_void;
use std::io;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr;

type Handle = *mut c_void;

const CREATE_SUSPENDED: u32 = 0x0000_0004;
const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: i32 = 9;
const TH32CS_SNAPTHREAD: u32 = 0x0000_0004;
const THREAD_SUSPEND_RESUME: u32 = 0x0002;
const INVALID_HANDLE: isize = -1;

// repr(C) mirrors of Win32 structures (winnt.h / tlhelp32.h); field order,
// widths and alignment padding match the SDK on x86_64 and aarch64.
#[repr(C)]
#[allow(dead_code)]
struct Basic {
    per_process_user_time: i64,
    per_job_user_time: i64,
    limit_flags: u32,
    min_working_set: usize,
    max_working_set: usize,
    active_process_limit: u32,
    affinity: usize,
    priority_class: u32,
    scheduling_class: u32,
}
#[repr(C)]
#[allow(dead_code)]
struct Io {
    read_ops: u64,
    write_ops: u64,
    other_ops: u64,
    read_bytes: u64,
    write_bytes: u64,
    other_bytes: u64,
}
#[repr(C)]
#[allow(dead_code)]
struct Extended {
    basic: Basic,
    io: Io,
    process_memory_limit: usize,
    job_memory_limit: usize,
    peak_process_memory_used: usize,
    peak_job_memory_used: usize,
}
#[repr(C)]
struct ThreadEntry {
    size: u32,
    usage: u32,
    id: u32,
    owner: u32,
    base: i32,
    delta: i32,
    flags: u32,
}

#[allow(non_snake_case)]
extern "system" {
    fn CreateJobObjectW(attributes: *mut c_void, name: *const u16) -> Handle;
    fn SetInformationJobObject(job: Handle, class: i32, info: *mut c_void, len: u32) -> i32;
    fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
    fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
    fn CloseHandle(handle: Handle) -> i32;
    fn CreateToolhelp32Snapshot(flags: u32, pid: u32) -> Handle;
    fn Thread32First(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn Thread32Next(snapshot: Handle, entry: *mut ThreadEntry) -> i32;
    fn OpenThread(access: u32, inherit: i32, tid: u32) -> Handle;
    fn ResumeThread(thread: Handle) -> u32;
}

pub struct Inner {
    job: Handle,
}

pub fn configure(cmd: &mut Command) -> io::Result<Inner> {
    cmd.creation_flags(CREATE_SUSPENDED | CREATE_NEW_PROCESS_GROUP);
    // SAFETY: no pointers from Rust are retained by the OS. `CreateJobObjectW`
    // with null attributes/name creates a new unnamed job; the returned handle
    // is checked for null and then owned by `Inner` (closed exactly once in
    // Drop). `info` is a fully zero-initialized POD `Extended`; its address is
    // passed with its exact `size_of`, which matches the documented layout of
    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION (class 9). On failure the handle is
    // closed before returning.
    unsafe {
        let job = CreateJobObjectW(ptr::null_mut(), ptr::null());
        if job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut info: Extended = std::mem::zeroed();
        info.basic.limit_flags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<Extended>() as u32,
        );
        if ok == 0 {
            let err = io::Error::last_os_error();
            CloseHandle(job);
            return Err(err);
        }
        Ok(Inner { job })
    }
}

/// Resume the primary thread of the just-spawned suspended child `pid`.
fn resume(pid: u32) -> io::Result<()> {
    // SAFETY: all buffers are stack PODs whose lifetime covers the calls; every
    // handle returned by the toolhelp/OpenThread APIs is checked and closed
    // exactly once on every path. `entry.size` is initialized before
    // Thread32First as the API requires.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
        if snap.is_null() || snap as isize == INVALID_HANDLE {
            return Err(io::Error::last_os_error());
        }
        let mut entry: ThreadEntry = std::mem::zeroed();
        entry.size = std::mem::size_of::<ThreadEntry>() as u32;
        let mut ok = Thread32First(snap, &mut entry);
        let mut resumed = false;
        let mut failure = None;
        while ok != 0 {
            if entry.owner == pid {
                let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.id);
                if thread.is_null() {
                    failure = Some(io::Error::last_os_error());
                    break;
                }
                let prev = ResumeThread(thread);
                let err = io::Error::last_os_error();
                CloseHandle(thread);
                if prev == u32::MAX {
                    failure = Some(err);
                    break;
                }
                resumed = true;
            }
            ok = Thread32Next(snap, &mut entry);
        }
        CloseHandle(snap);
        if let Some(err) = failure {
            Err(err)
        } else if resumed {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "suspended child thread not found",
            ))
        }
    }
}

impl Inner {
    pub fn attach(&mut self, child: &Child) -> io::Result<()> {
        // SAFETY: `self.job` is a live handle owned by `Inner` for its whole
        // lifetime (until Drop closes it). `child.as_raw_handle()` borrows a
        // valid process handle owned by `Child` for the duration of this call.
        // The child is still suspended because configure() set CREATE_SUSPENDED,
        // so no descendant can have been created before the assignment.
        let ok = unsafe { AssignProcessToJobObject(self.job, child.as_raw_handle() as Handle) };
        if ok == 0 {
            Err(io::Error::last_os_error())
        } else {
            resume(child.id())
        }
    }

    pub fn terminate(&mut self, child: &mut Child) {
        // SAFETY: `self.job` is the live owned handle from configure();
        // TerminateJobObject takes no pointers and signals every process in
        // the job. Failure (for example an already-empty job) is ignored and
        // the child handle is still killed and reaped below.
        unsafe {
            TerminateJobObject(self.job, 1);
        }
        let _ = child.kill();
        super::wait_bounded(child);
    }
}

impl Drop for Inner {
    fn drop(&mut self) {
        // SAFETY: `self.job` is owned by `Inner` and closed exactly once here;
        // the job was configured with JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, so
        // closing the last handle also kills any surviving job members.
        unsafe {
            CloseHandle(self.job);
        }
    }
}
