//! Everything that depends on the operating system.

use crate::art::TrayGlyph;
use crate::settings::TrayBattery;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::*;

#[cfg(not(windows))]
mod other;
#[cfg(not(windows))]
pub use other::*;

/// What the tray icon should look like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayLook {
    pub glyph: TrayGlyph,
    pub low: bool,
    pub tooltip: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    Open,
    Battery(TrayBattery),
    Alerts,
    SystemAccent,
    Autostart,
    Quit,
}
