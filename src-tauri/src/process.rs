//! Cross-platform process helpers.
//!
//! Unix keeps the original behaviour: children spawned as their own process
//! group, killed with `kill(-pid, SIGTERM/SIGKILL)`. Windows has no process
//! groups in the POSIX sense, so commands are hidden from the console
//! (`CREATE_NO_WINDOW`) and whole trees are terminated with `taskkill /T /F`.

#[cfg(unix)]
pub const SIGTERM: i32 = libc::SIGTERM;
#[cfg(unix)]
pub const SIGKILL: i32 = libc::SIGKILL;

/// Fallback constants for non-Unix platforms where the signal number is ignored.
#[cfg(not(unix))]
pub const SIGTERM: i32 = 15;
#[cfg(not(unix))]
pub const SIGKILL: i32 = 9;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// Hide console windows for CLI children spawned by the GUI and prevent flash
/// frames on Windows. No-op on Unix.
pub fn configure_command(cmd: &mut tokio::process::Command) {
    #[cfg(windows)]
    {
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(not(windows))]
    {
        let _ = cmd;
    }
}

/// Put the child in its own process group on Unix so `kill_group` can take
/// down helpers spawned by `coder ssh`. Windows relies on `taskkill /T`.
pub fn own_process_group(cmd: &mut tokio::process::Command) {
    #[cfg(unix)]
    {
        cmd.process_group(0);
    }
    #[cfg(not(unix))]
    {
        let _ = cmd;
    }
}

/// Kill the whole process tree rooted at `pid`.
///
/// On Unix, `signal` is sent to the child's process group (preserved from the
/// original implementation). On Windows, `taskkill /PID <pid> /T /F` is used
/// regardless of `signal`, with no console window.
pub fn kill_group(pid: u32, signal: i32) {
    #[cfg(unix)]
    if pid > 0 {
        unsafe {
            libc::kill(-(pid as i32), signal);
        }
    }
    #[cfg(windows)]
    {
        let _ = signal;
        if pid == 0 {
            return;
        }
        use std::os::windows::process::CommandExt;
        use std::process::{Command, Stdio};

        let _ = Command::new("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (pid, signal);
    }
}

#[cfg(test)]
mod tests {
    use super::{kill_group, SIGKILL, SIGTERM};

    #[test]
    fn killing_pid_zero_is_a_noop() {
        kill_group(0, SIGTERM);
        kill_group(0, SIGKILL);
    }
}
