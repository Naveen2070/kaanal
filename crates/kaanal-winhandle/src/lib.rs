//! Keeps a spawned daemon from inheriting the caller's pipes (RULES R1.46).
//!
//! A daemon started by `kaanal up -d` must not hold the pipe behind `$(kaanal up -d)` or a CI step
//! open for ever. On Windows, Rust's `Command` always spawns with `bInheritHandles = TRUE`, so the
//! std handles are made non-inheritable with `SetHandleInformation`. On Unix, `Command` replaces
//! only stdin, stdout and stderr: every other descriptor the caller passed (or that leaked into
//! this process) would go on to the daemon, so those are marked close-on-exec. Both calls need
//! `unsafe`; the workspace forbids `unsafe` everywhere else, so they live alone in this crate.
//!
//! On Windows only the three std handles are made non-inheritable; a
//! `PROC_THREAD_ATTRIBUTE_HANDLE_LIST` would cover every handle, but needs far more `unsafe` (out
//! of scope under R1.46).
//!
//! The lint table in this crate's `Cargo.toml` is a copy of the workspace one with only
//! `unsafe_code` different (`deny`, lifted by one `expect` per platform module): keep it in sync
//! with `[workspace.lints]`.

#![warn(missing_docs)]

/// Runs `f` so that a child spawned inside it does not inherit this process's pipes, then restores
/// the flags it changed (also if `f` panics). On Windows the stdin, stdout and stderr handles are
/// marked non-inheritable; on Unix every descriptor above stderr is marked close-on-exec. Handles
/// that are missing, invalid or already kept from children are left alone; any failure is ignored
/// (best effort). A child spawned inside `f` still gets its own stdio through explicit `Stdio`
/// values, which std duplicates for it.
///
/// Not safe to call from two threads at once (the flags are process-wide and the second call
/// would restore the first one's cleared state); the only caller is single-threaded.
pub fn without_inheritable_stdio<T>(f: impl FnOnce() -> T) -> T {
    imp::without_inheritable_stdio(f)
}

#[cfg(windows)]
#[expect(unsafe_code, reason = "R1.46: the one SetHandleInformation call")]
mod imp {
    use windows_sys::Win32::Foundation::GetHandleInformation;
    use windows_sys::Win32::Foundation::{
        HANDLE, HANDLE_FLAG_INHERIT, INVALID_HANDLE_VALUE, SetHandleInformation,
    };
    use windows_sys::Win32::System::Console::{
        GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
    };

    /// Handles whose inherit flag we cleared; set again on drop.
    struct Restore(Vec<HANDLE>);

    impl Drop for Restore {
        fn drop(&mut self) {
            for &h in &self.0 {
                // SAFETY: `h` was a valid std handle when recorded and `f` does not close std
                // handles; if it did, the value could be reused by another handle and we would
                // set the flag on that one, which is harmless (only the inherit flag is set).
                unsafe {
                    SetHandleInformation(h, HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT);
                }
            }
        }
    }

    pub fn without_inheritable_stdio<T>(f: impl FnOnce() -> T) -> T {
        let mut cleared = Vec::new();
        for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
            // SAFETY: GetStdHandle has no preconditions; it returns a handle or null/invalid.
            let h = unsafe { GetStdHandle(which) };
            if h.is_null() || h == INVALID_HANDLE_VALUE || cleared.contains(&h) {
                continue;
            }
            let mut flags = 0u32;
            // SAFETY: `h` is not null or invalid and `flags` is a valid out pointer.
            let known = unsafe { GetHandleInformation(h, &raw mut flags) } != 0;
            if known && flags & HANDLE_FLAG_INHERIT != 0 {
                // SAFETY: as above; only the inherit flag is changed.
                if unsafe { SetHandleInformation(h, HANDLE_FLAG_INHERIT, 0) } != 0 {
                    cleared.push(h);
                }
            }
        }
        let _restore = Restore(cleared);
        f()
    }
}

#[cfg(unix)]
#[expect(
    unsafe_code,
    reason = "R1.46: the fcntl calls on inherited descriptors"
)]
mod imp {
    use std::os::fd::RawFd;

    /// Descriptors we marked close-on-exec; unmarked again on drop.
    struct Restore(Vec<RawFd>);

    impl Drop for Restore {
        fn drop(&mut self) {
            for &fd in &self.0 {
                // SAFETY: fcntl takes any integer; a closed one answers EBADF. Only the
                // close-on-exec flag, the sole descriptor flag, is changed.
                unsafe {
                    libc::fcntl(fd, libc::F_SETFD, 0);
                }
            }
        }
    }

    pub fn without_inheritable_stdio<T>(f: impl FnOnce() -> T) -> T {
        // `/dev/fd` lists this process's open descriptors on Linux and macOS. The list is
        // collected first: it includes the one used to read it, closed by the time we go on.
        let open: Vec<RawFd> = std::fs::read_dir("/dev/fd")
            .into_iter()
            .flatten()
            .filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
            .collect();
        let mut marked = Vec::new();
        for fd in open.into_iter().filter(|&fd| fd > libc::STDERR_FILENO) {
            // SAFETY: as above; F_GETFD only reads.
            let flags = unsafe { libc::fcntl(fd, libc::F_GETFD) };
            if flags < 0 || flags & libc::FD_CLOEXEC != 0 {
                continue;
            }
            // SAFETY: as above; only the close-on-exec flag is set.
            if unsafe { libc::fcntl(fd, libc::F_SETFD, flags | libc::FD_CLOEXEC) } == 0 {
                marked.push(fd);
            }
        }
        let _restore = Restore(marked);
        f()
    }
}

#[cfg(not(any(unix, windows)))]
mod imp {
    pub fn without_inheritable_stdio<T>(f: impl FnOnce() -> T) -> T {
        f()
    }
}
