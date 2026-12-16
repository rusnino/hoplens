//! Ctrl-C ends `ping` and `trace` early with what they have, like ping(8):
//! the first SIGINT only sets a flag that the loops check; a second one ends
//! the process at once (the handler is reset to the default when it runs).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

static INTERRUPTED: AtomicBool = AtomicBool::new(false);

#[cfg(unix)]
extern "C" fn on_sigint(_: libc::c_int) {
    // Only an atomic store: async-signal-safe.
    INTERRUPTED.store(true, Ordering::SeqCst);
}

/// Windows runs this on a thread of its own: TRUE handles the first Ctrl-C
/// (or Ctrl-Break); FALSE on the second lets the default handler end the
/// process.
#[cfg(windows)]
unsafe extern "system" fn on_ctrl(kind: u32) -> windows_sys::core::BOOL {
    use windows_sys::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT};
    if kind != CTRL_C_EVENT && kind != CTRL_BREAK_EVENT {
        return 0;
    }
    i32::from(!INTERRUPTED.swap(true, Ordering::SeqCst))
}

/// Catch the next Ctrl-C instead of dying from it.
#[cfg(windows)]
pub fn catch() {
    // SAFETY: registers a handler that only touches an atomic.
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(Some(on_ctrl), 1);
    }
}

/// Catch the next Ctrl-C instead of dying from it.
#[cfg(unix)]
pub fn catch() {
    // SAFETY: a plain sigaction whose handler only stores an atomic. Without
    // SA_RESTART a receive that is waiting for a reply returns at once, so
    // Ctrl-C does not wait out the timeout; SA_RESETHAND makes a second
    // Ctrl-C kill the process (e.g. during the name lookups).
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = on_sigint as extern "C" fn(libc::c_int) as libc::sighandler_t;
        action.sa_flags = libc::SA_RESETHAND;
        libc::sigemptyset(&mut action.sa_mask);
        libc::sigaction(libc::SIGINT, &action, std::ptr::null_mut());
    }
}

/// Whether Ctrl-C has been pressed since `catch`.
pub fn interrupted() -> bool {
    INTERRUPTED.load(Ordering::SeqCst)
}

/// `std::thread::sleep`, but over early on Ctrl-C.
pub fn sleep(d: Duration) {
    let end = Instant::now() + d;
    while !interrupted() {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        std::thread::sleep(left.min(Duration::from_millis(50)));
    }
}

/// Runs `f` on its own thread and returns its result, or `None` as soon as
/// Ctrl-C comes (the thread then finishes on its own). For a probe that may
/// wait out a long timeout: the core keeps waiting through EINTR, as a
/// library should.
pub fn unless_interrupted<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    loop {
        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(v) => return Some(v),
            Err(RecvTimeoutError::Timeout) if interrupted() => return None,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => panic!("the probe thread panicked"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_finished_job_is_taken() {
        // Whatever the flag says: a result already there wins.
        assert_eq!(unless_interrupted(|| 7), Some(7));
    }

    #[cfg(unix)]
    #[test]
    fn sleep_ends_early_once_interrupted() {
        // The only test that touches the flag (tests share the process).
        catch();
        let started = Instant::now();
        sleep(Duration::from_millis(30));
        assert!(started.elapsed() >= Duration::from_millis(30));
        // SAFETY: raise is async-signal-safe; the handler is installed above.
        unsafe {
            libc::raise(libc::SIGINT);
        }
        assert!(interrupted());
        let started = Instant::now();
        sleep(Duration::from_secs(30));
        assert!(started.elapsed() < Duration::from_secs(1));
        // A slow probe is abandoned at once...
        let started = Instant::now();
        let slow = unless_interrupted(|| std::thread::sleep(Duration::from_secs(30)));
        assert!(slow.is_none() && started.elapsed() < Duration::from_secs(1));
        // ...one that is done is still taken.
        assert_eq!(unless_interrupted(|| 7), Some(7));
    }
}
