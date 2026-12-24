//! Versioned GameStream plugin boundary. Loads only for an explicit Sunshine session.
use crate::error::{Result, WinError};
use libloading::os::windows::Library;
use std::path::Path;

type Run = unsafe extern "C" fn(*const u8, usize, *mut u16, usize) -> i32;
type Stop = unsafe extern "C" fn();
type Stats = unsafe extern "C" fn(*mut u64);
pub struct MoonTransport {
    _library: Library,
    run: Run,
    stop: Stop,
    stats: Stats,
}
impl MoonTransport {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.is_absolute() {
            return Err(WinError::RelativePath(path.into()));
        }
        // Only the supplied install directory and System32 may resolve plugin dependencies.
        // SAFETY: this first-party plugin implements the fixed v1 ABI below. The retained
        // library handle outlives all copied symbols including stop/stat reads on other threads.
        unsafe {
            let lib = Library::load_with_flags(path, 0x00000100 | 0x00000800)?;
            let run = *lib.get::<Run>(b"mrg_moon_run_v1\0")?;
            let stop = *lib.get::<Stop>(b"mrg_moon_stop_v1\0")?;
            let stats = *lib.get::<Stats>(b"mrg_moon_stats_v1\0")?;
            Ok(Self {
                _library: lib,
                run,
                stop,
                stats,
            })
        }
    }
    /// Blocks through native negotiation, presentation, and local disconnection.
    pub fn run(&self, profile: &[u8]) -> Result<()> {
        let mut reason = [0u16; 1024];
        // SAFETY: both slices stay alive throughout the call, lengths match the allocated buffers.
        let code = unsafe {
            (self.run)(
                profile.as_ptr(),
                profile.len(),
                reason.as_mut_ptr(),
                reason.len(),
            )
        };
        if code == 0 {
            return Ok(());
        }
        let n = reason.iter().position(|&w| w == 0).unwrap_or(reason.len());
        Err(WinError::Renderer(format!(
            "Sunshine {code}: {}",
            String::from_utf16_lossy(&reason[..n])
        )))
    }
    pub fn stop(&self) {
        // SAFETY: the v1 stop hook is thread-safe and idempotent.
        unsafe { (self.stop)() }
    }
    pub fn stats(&self) -> [u64; 5] {
        let mut values = [0; 5];
        // SAFETY: the v1 callback takes exactly five uint64 counters.
        unsafe { (self.stats)(values.as_mut_ptr()) };
        values
    }
}
