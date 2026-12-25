//! Windows: Bluetooth, tray icon, notifications and shell integration.

mod bluetooth;
mod shell;
mod tray;

pub use bluetooth::start_link;
pub use shell::*;
pub use tray::Tray;
