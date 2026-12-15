mod session;

#[cfg(target_os = "windows")]
mod windows;

#[cfg(target_os = "linux")]
mod linux;

pub use session::TimeTrackingMode;
pub use session::running_games;
pub(crate) use session::{MonitoredSession, finalize_monitored_session};
pub(crate) use session::{has_sessions, is_running, track_launch};

#[cfg(target_os = "windows")]
pub use windows::*;

#[cfg(target_os = "linux")]
pub use linux::*;
