//! Protocol, model table and device logic for Nothing and CMF earbuds.
//!
//! Nothing here touches Bluetooth or the UI: `Controller` turns user actions
//! into outgoing frames and incoming bytes into `DeviceState`, driven by a
//! millisecond clock the caller supplies.

pub mod codec;
pub mod controller;
pub mod frame;
pub mod low_battery;
pub mod models;
pub mod sim;
pub mod state;

pub use codec::*;
pub use controller::Controller;
pub use low_battery::{BatteryPart, LowBatteryAlert, LowBatteryTracker};
pub use models::*;
pub use state::*;
