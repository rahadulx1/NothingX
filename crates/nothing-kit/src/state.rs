//! Snapshot of everything the panel shows about the connected earbuds.

use std::collections::{BTreeMap, BTreeSet};

use crate::codec::*;
use crate::models::{Capabilities, Side};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Toggle {
    InEar,
    LowLatency,
    PersonalSound,
}

impl Toggle {
    pub const ALL: [Self; 3] = [Self::InEar, Self::LowLatency, Self::PersonalSound];
}

/// A value the earbuds report, plus whether a change to it is unconfirmed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Setting<T> {
    /// None until the first report.
    pub value: Option<T>,
    pub pending: bool,
}

impl<T> Default for Setting<T> {
    fn default() -> Self {
        Self { value: None, pending: false }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DualState {
    pub enabled: Setting<bool>,
    pub devices: Vec<DualDevice>,
    /// Device currently being connected or disconnected.
    pub busy: Option<Mac>,
}

impl DualState {
    pub const MAX_CONNECTED: usize = 2;

    pub fn connected_count(&self) -> usize {
        self.devices.iter().filter(|d| d.connected).count()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GestureState {
    /// (side, gesture type) -> raw action code
    pub codes: BTreeMap<(Side, u8), u8>,
    pub pending: BTreeSet<(Side, u8)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EarTipTest {
    #[default]
    Idle,
    Running,
    Finished(EarTipFit, EarTipFit),
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceState {
    pub connected: bool,
    /// Earbuds the control channel is being opened to.
    pub connecting: Option<String>,
    pub name: String,
    pub address: String,
    /// False for a model missing from the table (fallback features).
    pub recognized: bool,
    pub capabilities: Capabilities,
    pub battery: Battery,
    pub noise: Setting<Noise>,
    pub bass: Setting<Bass>,
    pub toggles: [Setting<bool>; 3],
    pub spatial: Setting<SpatialMode>,
    pub eq_preset: Setting<u8>,
    pub custom_eq: Option<CustomEq>,
    pub dual: DualState,
    pub gestures: GestureState,
    pub ear_tip: EarTipTest,
    pub ringing: Option<RingTarget>,
    pub firmware: Option<String>,
    pub serial: Option<String>,
}

impl Default for DeviceState {
    fn default() -> Self {
        Self {
            connected: false,
            connecting: None,
            name: String::new(),
            address: String::new(),
            recognized: true,
            capabilities: Capabilities::none(),
            battery: Battery::default(),
            noise: Setting::default(),
            bass: Setting::default(),
            toggles: [Setting::default(); 3],
            spatial: Setting::default(),
            eq_preset: Setting::default(),
            custom_eq: None,
            dual: DualState::default(),
            gestures: GestureState::default(),
            ear_tip: EarTipTest::Idle,
            ringing: None,
            firmware: None,
            serial: None,
        }
    }
}

impl DeviceState {
    pub fn toggle(&self, toggle: Toggle) -> Setting<bool> {
        self.toggles[toggle as usize]
    }
}
