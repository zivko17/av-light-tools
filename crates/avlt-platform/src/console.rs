//! The console window of a console-subsystem executable: telling a double-click from a
//! terminal launch, and maximizing the window Windows opened for a double-click.

/// `true` when this process is the only one attached to its console, i.e. Windows
/// created the console for it (double-click in Explorer) rather than a terminal.
/// Always `false` outside Windows or without a console.
pub fn owns_console_alone() -> bool {
    imp::console_process_count() == 1
}

/// Maximizes this process's own console window. Only acts when `owns_console_alone()`,
/// so a terminal the user already had open is never touched. Returns `false` when there
/// is no such window, the call fails, or outside Windows. Never errors.
pub fn maximize_window() -> bool {
    owns_console_alone() && imp::maximize()
}

#[cfg(windows)]
mod imp {
    use windows::Win32::System::Console::{GetConsoleProcessList, GetConsoleWindow};
    use windows::Win32::UI::WindowsAndMessaging::{SW_MAXIMIZE, ShowWindow};

    pub fn console_process_count() -> u32 {
        let mut pids = [0u32; 4];
        // SAFETY: the buffer is a valid, writable slice; the API writes at most its length.
        unsafe { GetConsoleProcessList(&mut pids) }
    }

    pub fn maximize() -> bool {
        // SAFETY: GetConsoleWindow takes no arguments; it returns null without a console.
        let hwnd = unsafe { GetConsoleWindow() };
        if hwnd.0.is_null() {
            return false;
        }
        // SAFETY: `hwnd` is the live console window handle just obtained. ShowWindow
        // returns the previous visibility, not success, so the result is only "we asked".
        let _ = unsafe { ShowWindow(hwnd, SW_MAXIMIZE) };
        true
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn console_process_count() -> u32 {
        0
    }

    pub fn maximize() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_test_run_does_not_own_its_console_alone() {
        // cargo (and the terminal) share the test's console, or there is none (CI).
        assert!(!owns_console_alone());
    }

    #[cfg(not(windows))]
    #[test]
    fn maximize_is_false_off_windows() {
        assert!(!maximize_window());
    }
}
