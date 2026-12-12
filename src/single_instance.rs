//! One NoteSys at a time. Two copies writing the same library would overwrite each other, so a
//! second launch (for example a double-clicked `.notes` file) hands its files to the running copy
//! and exits. The running copy polls a small folder of request files.

use std::fs::{File, OpenOptions, TryLockError};
use std::path::{Path, PathBuf};

/// Held for the whole run; dropping it releases the lock.
pub struct Guard {
    _file: Option<File>,
}

/// What a second launch asked for.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    pub paths: Vec<PathBuf>,
}

fn run_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("NoteSys").join("run")
}

/// `Some(guard)`: this is the only NoteSys, keep the guard alive. `None`: another one is running.
pub fn acquire() -> Option<Guard> {
    acquire_in(&run_dir())
}

pub fn acquire_in(dir: &Path) -> Option<Guard> {
    let _ = std::fs::create_dir_all(dir);
    let Ok(file) = OpenOptions::new().create(true).write(true).truncate(false).open(dir.join("instance.lock")) else {
        // Cannot even create the lock (read-only profile): run anyway rather than refuse to start.
        return Some(Guard { _file: None });
    };
    match file.try_lock() {
        Ok(()) => Some(Guard { _file: Some(file) }),
        Err(TryLockError::WouldBlock) => None,
        Err(TryLockError::Error(_)) => Some(Guard { _file: None }),
    }
}

/// Ask the running copy to open `paths` (and to come to the front).
pub fn forward(paths: &[PathBuf]) {
    forward_to(&run_dir(), paths);
}

pub fn forward_to(dir: &Path, paths: &[PathBuf]) {
    let req = dir.join("requests");
    if std::fs::create_dir_all(&req).is_err() {
        return;
    }
    let name = format!("{}-{}.txt", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0));
    let body: String = paths.iter().map(|p| format!("{}\n", p.display())).collect();
    // Write under a temporary name and rename, so the reader never sees half a file.
    let tmp = req.join(format!("{name}.part"));
    if std::fs::write(&tmp, body).is_ok() {
        let _ = std::fs::rename(&tmp, req.join(name));
    }
}

/// Collect and remove the requests that arrived since the last call.
pub fn take_requests() -> Vec<Request> {
    take_requests_in(&run_dir())
}

pub fn take_requests_in(dir: &Path) -> Vec<Request> {
    let req = dir.join("requests");
    let Ok(rd) = std::fs::read_dir(&req) else { return Vec::new() };
    let mut files: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "txt")).collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        let body = std::fs::read_to_string(&f).unwrap_or_default();
        let _ = std::fs::remove_file(&f);
        out.push(Request { paths: body.lines().filter(|l| !l.trim().is_empty()).map(PathBuf::from).collect() });
    }
    out
}

/// Wake the UI when a request arrives, so a forwarded file opens promptly even when idle.
/// On Windows uses blocking OS directory-change notifications (`FindFirstChangeNotificationW` +
/// `WaitForSingleObject`) for zero-CPU / zero-disk-polling idle sleep; falls back cleanly if unavailable.
pub fn watch(ctx: egui::Context) {
    let req = run_dir().join("requests");
    let _ = std::fs::create_dir_all(&req);
    let _ = std::thread::Builder::new().name("instance-watch".into()).spawn(move || {
        #[cfg(windows)]
        {
            if watch_windows_zero_poll(&req, &ctx) {
                return;
            }
        }
        loop {
            std::thread::sleep(std::time::Duration::from_millis(750));
            let waiting = std::fs::read_dir(&req)
                .is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "txt"))));
            if waiting {
                ctx.request_repaint();
            }
        }
    });
}

#[cfg(windows)]
fn watch_windows_zero_poll(req: &Path, ctx: &egui::Context) -> bool {
    use std::os::windows::ffi::OsStrExt;
    const FILE_NOTIFY_CHANGE_FILE_NAME: u32 = 0x0000_0001;
    const INFINITE: u32 = 0xFFFF_FFFF;
    const INVALID_HANDLE: isize = -1;
    unsafe extern "system" {
        fn FindFirstChangeNotificationW(path: *const u16, watch_subtree: i32, filter: u32) -> isize;
        fn FindNextChangeNotification(handle: isize) -> i32;
        fn FindCloseChangeNotification(handle: isize) -> i32;
        fn WaitForSingleObject(handle: isize, ms: u32) -> u32;
    }
    let wide: Vec<u16> = req.as_os_str().encode_wide().chain(Some(0)).collect();
    // SAFETY: `wide` is null-terminated UTF-16; handle is closed before return.
    let handle = unsafe { FindFirstChangeNotificationW(wide.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME) };
    if handle == 0 || handle == INVALID_HANDLE {
        return false;
    }
    loop {
        let waiting = std::fs::read_dir(req)
            .is_ok_and(|mut d| d.any(|e| e.is_ok_and(|e| e.path().extension().is_some_and(|x| x == "txt"))));
        if waiting {
            ctx.request_repaint();
        }
        // Block silently in kernel wait until a new file is renamed into `requests/` (0% idle CPU).
        let rc = unsafe { WaitForSingleObject(handle, INFINITE) };
        if rc != 0 {
            break;
        }
        ctx.request_repaint();
        if unsafe { FindNextChangeNotification(handle) } == 0 {
            break;
        }
    }
    unsafe { FindCloseChangeNotification(handle) };
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_first_copy_gets_the_lock() {
        let tmp = tempfile::tempdir().unwrap();
        let first = acquire_in(tmp.path());
        assert!(first.is_some());
        assert!(acquire_in(tmp.path()).is_none(), "a second copy is told to hand over");
        drop(first);
        assert!(acquire_in(tmp.path()).is_some(), "the lock is free again once the first copy quits");
    }

    #[test]
    fn requests_arrive_in_order_and_are_removed() {
        let tmp = tempfile::tempdir().unwrap();
        forward_to(tmp.path(), &[PathBuf::from("/a/one.notes")]);
        std::thread::sleep(std::time::Duration::from_millis(2));
        forward_to(tmp.path(), &[]);
        let got = take_requests_in(tmp.path());
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].paths, vec![PathBuf::from("/a/one.notes")]);
        assert!(got[1].paths.is_empty(), "a bare second launch only asks for the window to come forward");
        assert!(take_requests_in(tmp.path()).is_empty());
    }
}
