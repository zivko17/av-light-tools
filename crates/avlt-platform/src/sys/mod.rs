//! System access (info, telemetry, processes, devices, services).

pub mod audio;
pub mod battery;
pub mod cleanup;
pub mod disks;
pub mod info;
pub mod monitors;
pub mod processes;
pub mod services;
pub mod startup;
pub mod telemetry;
pub mod usb;
pub mod weather;

use std::path::Path;

pub use audio::audio_devices;
pub use battery::battery;
pub use cleanup::{
    CleanupTarget, analyze as analyze_cleanup, cleanup, cleanup_cancellable, cleanup_targets,
};
pub use disks::{disks, fixed_volumes};
pub use info::info;
pub use monitors::{displays, monitors, set_mode};
pub use processes::{TopSampler, find_processes, kill, kill_all};
pub use services::{audio_services, restart_service};
pub use startup::startup_entries;
pub use telemetry::TelemetrySampler;
pub use usb::usb_devices;
pub use weather::fetch_weather;

use crate::Result;

/// Plays a tone on the PC speaker / default output (Timer.ps1 `[console]::beep`).
pub fn beep(frequency_hz: u32, duration_ms: u32) -> Result<()> {
    imp::beep(frequency_hz, duration_ms)
}

/// Opens `path` with its default program, as a double-click would (Search.ps1
/// `Start-Process`).
pub fn open_path(path: &Path) -> Result<()> {
    imp::open_path(path)
}

/// Shows `path` selected in an Explorer window, without opening it
/// (`explorer.exe /select,<path>`): for files that would run if opened.
pub fn reveal_path(path: &Path) -> Result<()> {
    imp::reveal_path(path)
}

#[cfg(windows)]
mod imp {
    use std::path::Path;

    use crate::{Error, Result};

    pub fn beep(frequency_hz: u32, duration_ms: u32) -> Result<()> {
        // SAFETY: plain Win32 call without pointers.
        unsafe { windows::Win32::System::Diagnostics::Debug::Beep(frequency_hz, duration_ms) }
            .map_err(|e| Error::Other(format!("beep: {}", e.message().trim())))
    }

    pub fn open_path(path: &Path) -> Result<()> {
        // explorer.exe hands the file to its registered program (or opens the folder).
        let explorer = crate::process::find_tool("explorer", "-")?;
        std::process::Command::new(explorer).arg(path).spawn()?;
        Ok(())
    }

    pub fn reveal_path(path: &Path) -> Result<()> {
        use std::os::windows::process::CommandExt;
        let explorer = crate::process::find_tool("explorer", "-")?;
        // Explorer parses `/select,"<path>"` itself; Windows paths cannot hold a `"`.
        std::process::Command::new(explorer)
            .raw_arg(format!("/select,\"{}\"", path.display()))
            .spawn()?;
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::Path;

    use crate::{Error, Result};

    pub fn beep(_frequency_hz: u32, _duration_ms: u32) -> Result<()> {
        Err(Error::Unsupported)
    }

    pub fn open_path(_path: &Path) -> Result<()> {
        Err(Error::Unsupported)
    }

    pub fn reveal_path(_path: &Path) -> Result<()> {
        Err(Error::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    // Not on Windows: there it would open an Explorer window.
    #[cfg(not(windows))]
    #[test]
    fn reveal_is_unsupported_off_windows() {
        let r = super::reveal_path(std::path::Path::new("setup.exe"));
        assert!(matches!(r, Err(crate::Error::Unsupported)), "{r:?}");
    }
}
