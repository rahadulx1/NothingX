//! Command ids and payload codecs. Values referenced from ear-web.

pub mod cmd {
    pub const GET_BATTERY: u16 = 0xC007;
    pub const GET_NOISE: u16 = 0xC01E;
    pub const SET_NOISE: u16 = 0xF00F;
    pub const GET_BASS: u16 = 0xC04E;
    pub const SET_BASS: u16 = 0xF051;
    pub const GET_IN_EAR: u16 = 0xC00E;
    pub const SET_IN_EAR: u16 = 0xF004;
    pub const GET_LOW_LATENCY: u16 = 0xC041;
    pub const SET_LOW_LATENCY: u16 = 0xF040;
    pub const GET_FIRMWARE: u16 = 0xC042;
    pub const RING: u16 = 0xF002;
    /// Presets: Nothing models use "EQ", CMF models "listening mode".
    pub const GET_EQ: u16 = 0xC01F;
    pub const SET_EQ: u16 = 0xF010;
    pub const GET_LISTENING_MODE: u16 = 0xC050;
    pub const SET_LISTENING_MODE: u16 = 0xF01D;
    pub const GET_CUSTOM_EQ: u16 = 0xC044;
    pub const SET_CUSTOM_EQ: u16 = 0xF041;
    pub const GET_SPATIAL: u16 = 0xC04F;
    pub const SET_SPATIAL: u16 = 0xF052;
    pub const GET_DUAL_ENABLE: u16 = 0xC027;
    pub const SET_DUAL_ENABLE: u16 = 0xF01A;
    pub const GET_DUAL_LIST: u16 = 0xC028;
    pub const SET_DUAL_CONNECT: u16 = 0xF01B;
    /// Personal Sound: Mimi (older Nothing models) or Audiodo (newer ones).
    pub const GET_MIMI: u16 = 0xC022;
    pub const SET_MIMI: u16 = 0xF015;
    pub const GET_AUDIODO: u16 = 0xC05A;
    pub const SET_AUDIODO: u16 = 0xF05C;
    pub const GET_GESTURES: u16 = 0xC018;
    pub const SET_GESTURE: u16 = 0xF003;
    pub const GET_SERIAL: u16 = 0xC006;
    pub const START_EAR_TIP_TEST: u16 = 0xF014;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatteryLevel {
    pub level: u8,
    pub charging: bool,
}

impl BatteryLevel {
    pub fn is_low(self) -> bool {
        !self.charging && self.level <= 20
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Battery {
    pub left: Option<BatteryLevel>,
    pub right: Option<BatteryLevel>,
    pub case: Option<BatteryLevel>,
    /// Single battery of headphones and neckbands.
    pub single: Option<BatteryLevel>,
}

/// payload: [count, (part, level | 0x80 charging) x count]
pub fn decode_battery(p: &[u8]) -> Battery {
    let mut battery = Battery::default();
    let count = usize::from(p.first().copied().unwrap_or(0));
    for pair in p.get(1..).unwrap_or(&[]).as_chunks::<2>().0.iter().take(count) {
        let value = Some(BatteryLevel { level: pair[1] & 0x7F, charging: pair[1] & 0x80 != 0 });
        match pair[0] {
            2 => battery.left = value,
            3 => battery.right = value,
            4 => battery.case = value,
            6 => battery.single = value,
            _ => {}
        }
    }
    battery
}

// MARK: Noise control

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AncStrength {
    Low,
    Mid,
    High,
    Adaptive,
}

impl AncStrength {
    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Mid => "Mid",
            Self::High => "High",
            Self::Adaptive => "Adaptive",
        }
    }
}

/// One wire code covers both the mode and the cancellation strength.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Noise {
    Anc(AncStrength),
    Transparency,
    Off,
}

pub fn decode_noise(p: &[u8]) -> Option<Noise> {
    Some(match p.get(1)? {
        1 => Noise::Anc(AncStrength::High),
        2 => Noise::Anc(AncStrength::Mid),
        3 => Noise::Anc(AncStrength::Low),
        4 => Noise::Anc(AncStrength::Adaptive),
        5 => Noise::Off,
        7 => Noise::Transparency,
        _ => return None,
    })
}

pub fn encode_noise(noise: Noise) -> [u8; 3] {
    let code = match noise {
        Noise::Anc(AncStrength::High) => 1,
        Noise::Anc(AncStrength::Mid) => 2,
        Noise::Anc(AncStrength::Low) => 3,
        Noise::Anc(AncStrength::Adaptive) => 4,
        Noise::Off => 5,
        Noise::Transparency => 7,
    };
    [1, code, 0]
}

// MARK: Bass Enhance

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bass {
    pub enabled: bool,
    pub level: u8,
}

/// Most models use 5 levels sent as level x 2. A few use 3 steps sent as
/// 0 / 5 / 10 where 0 means off; those become off + levels 1..2.
/// The level is None when it doesn't fit the model.
pub fn decode_bass(p: &[u8], steps: u8) -> (bool, Option<u8>) {
    let wire = p.get(1).copied().unwrap_or(0);
    let level = match (steps, wire) {
        (3, 5) => Some(1),
        (3, 10) => Some(2),
        (3, _) => None,
        (_, 2..=10) if wire % 2 == 0 => Some(wire / 2),
        _ => None,
    };
    (p.first() == Some(&1), level)
}

pub fn encode_bass(bass: Bass, steps: u8) -> [u8; 2] {
    let wire = match (steps, bass.enabled, bass.level) {
        (3, true, level @ 1..=2) => level * 5,
        (3, ..) => 0,
        (_, _, level) => level.saturating_mul(2),
    };
    [u8::from(bass.enabled), wire]
}

// MARK: Simple values

pub fn decode_in_ear(p: &[u8]) -> bool {
    p.get(2) == Some(&1)
}

pub fn encode_in_ear(on: bool) -> [u8; 3] {
    [1, 1, u8::from(on)]
}

/// [1 = on, 2 = off]
pub fn encode_low_latency(on: bool) -> [u8; 2] {
    [if on { 1 } else { 2 }, 0]
}

/// Low latency, Personal Sound and dual connection all report [1 = on].
pub fn decode_flag(p: &[u8]) -> bool {
    p.first() == Some(&1)
}

fn text(p: &[u8]) -> String {
    let bytes: Vec<u8> = p.iter().copied().filter(|b| *b != 0).collect();
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn decode_firmware(p: &[u8]) -> Option<String> {
    let text = text(p).trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Text lines "device,type,value"; type 4 is the serial number.
pub fn decode_serial(p: &[u8]) -> Option<String> {
    text(p).lines().find_map(|line| {
        let parts: Vec<&str> = line.split(',').collect();
        let value = parts.get(2)?.trim();
        (parts.len() == 3 && parts[1].parse() == Ok(4) && !value.is_empty()).then(|| value.to_owned())
    })
}

// MARK: Find Buds

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingStyle {
    /// Left and right separately.
    Buds,
    /// One sound for the whole device.
    Headphone,
    /// Nothing ear (1).
    Single,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RingTarget {
    Left,
    Right,
    All,
}

pub fn encode_ring(style: RingStyle, target: RingTarget, on: bool) -> Vec<u8> {
    let on = u8::from(on);
    match style {
        RingStyle::Single => vec![on],
        RingStyle::Headphone => vec![6, on],
        RingStyle::Buds => vec![if target == RingTarget::Left { 2 } else { 3 }, on],
    }
}

// MARK: Ear tip fit test

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EarTipFit {
    Good,
    Poor,
    NotInEar,
}

/// payload: [left, right]
pub fn decode_ear_tip(p: &[u8]) -> (EarTipFit, EarTipFit) {
    let fit = |i: usize| match p.get(i) {
        Some(0) => EarTipFit::Good,
        Some(1) => EarTipFit::Poor,
        _ => EarTipFit::NotInEar,
    };
    (fit(0), fit(1))
}

// MARK: Custom EQ

/// Gains in dB, -6..=6.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CustomEq {
    pub bass: i32,
    pub mid: i32,
    pub treble: i32,
}

impl CustomEq {
    pub fn clamped(self) -> Self {
        let c = |v: i32| v.clamp(-6, 6);
        Self { bass: c(self.bass), mid: c(self.mid), treble: c(self.treble) }
    }
}

const BAND_BYTES: usize = 13;

/// payload: [count, total gain f32, (type u8, gain f32, freq f32, q f32) x count,
/// 3 zero bytes x count]. Types: 0 low shelf, 1 peak, 2 high shelf.
pub fn decode_custom_eq(p: &[u8]) -> CustomEq {
    let mut eq = CustomEq::default();
    let count = usize::from(p.first().copied().unwrap_or(0));
    for band in p.get(5..).unwrap_or(&[]).chunks(BAND_BYTES).take(count) {
        let Some(&[kind, a, b, c, d]) = band.first_chunk::<5>() else { break };
        let gain = f32::from_le_bytes([a, b, c, d]).round() as i32;
        match kind {
            0 => eq.bass = gain,
            1 => eq.mid = gain,
            2 => eq.treble = gain,
            _ => {}
        }
    }
    eq.clamped()
}

/// `treble_hz` differs per model (3400, 3500 or 6900 Hz).
pub fn encode_custom_eq(eq: CustomEq, treble_hz: u16) -> Vec<u8> {
    let bands = [
        (1u8, eq.mid as f32, 980.0, 0.7f32),
        (2, eq.treble as f32, f32::from(treble_hz), 1.0),
        (0, eq.bass as f32, 140.0, 0.8),
    ];
    // Overall gain drops by the largest boost so the result doesn't clip.
    let boost = eq.bass.max(eq.mid).max(eq.treble).max(0);
    let mut out = vec![bands.len() as u8];
    out.extend_from_slice(&(-(boost as f32)).to_le_bytes());
    for (kind, gain, freq, q) in bands {
        out.push(kind);
        for value in [gain, freq, q] {
            out.extend_from_slice(&value.to_le_bytes());
        }
    }
    out.extend_from_slice(&[0; 9]);
    out
}

// MARK: Spatial audio

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpatialMode {
    Off,
    HeadTracked,
    Fixed,
    Concert,
    Theatre,
    Game,
}

impl SpatialMode {
    pub const ALL: [Self; 6] = [Self::Off, Self::HeadTracked, Self::Fixed, Self::Concert, Self::Theatre, Self::Game];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::HeadTracked => "Head Tracked",
            Self::Fixed => "Fixed",
            Self::Concert => "Concert",
            Self::Theatre => "Theatre",
            Self::Game => "Game",
        }
    }

    /// [mode, head tracking]
    pub fn wire(self) -> [u8; 2] {
        match self {
            Self::Off => [0, 0],
            Self::HeadTracked => [1, 1],
            Self::Fixed => [1, 0],
            Self::Concert => [2, 0],
            Self::Theatre => [3, 0],
            Self::Game => [4, 0],
        }
    }

    /// Modes in a model's capability mask; empty means no spatial audio.
    pub fn from_mask(mask: u8) -> Vec<Self> {
        if mask == 0 {
            return Vec::new();
        }
        let has = |mode: &Self| match mode {
            Self::Off => true,
            Self::HeadTracked => mask & 0x01 != 0,
            Self::Fixed => mask & 0x02 != 0,
            Self::Concert => mask & 0x08 != 0,
            Self::Theatre => mask & 0x10 != 0,
            Self::Game => mask & 0x20 != 0,
        };
        Self::ALL.into_iter().filter(has).collect()
    }
}

pub fn decode_spatial(p: &[u8]) -> SpatialMode {
    let mode = p.first().copied().unwrap_or(0);
    if p.get(1) == Some(&1) {
        return SpatialMode::HeadTracked;
    }
    SpatialMode::ALL.into_iter().find(|m| m.wire() == [mode, 0]).unwrap_or(SpatialMode::Off)
}

// MARK: Dual connection

pub type Mac = [u8; 6];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DualDevice {
    pub mac: Mac,
    pub name: String,
    /// The computer this app runs on.
    pub is_self: bool,
    pub connected: bool,
}

/// One page of remembered devices:
/// [?, ?, count, (flags, mac x 6, name length, name) x count].
/// flags: high nibble = this device, low nibble = connected.
pub fn decode_dual_list(p: &[u8]) -> Vec<DualDevice> {
    let mut devices = Vec::new();
    let mut rest = p.get(3..).unwrap_or(&[]);
    for _ in 0..p.get(2).copied().unwrap_or(0) {
        let Some((head, tail)) = rest.split_first_chunk::<8>() else { break };
        let name_end = usize::from(head[7] & 0x7F).min(tail.len());
        devices.push(DualDevice {
            mac: [head[1], head[2], head[3], head[4], head[5], head[6]],
            name: String::from_utf8_lossy(&tail[..name_end]).into_owned(),
            is_self: head[0] & 0xF0 != 0,
            connected: head[0] & 0x0F != 0,
        });
        rest = &tail[name_end..];
    }
    devices
}

/// payload: [connected, mac x 6]
pub fn decode_dual_event(p: &[u8]) -> Option<(Mac, bool)> {
    let mac = p.get(1..7)?.try_into().ok()?;
    Some((mac, p[0] == 1))
}

pub fn encode_dual_connect(mac: Mac, connect: bool) -> Vec<u8> {
    let mut out = vec![u8::from(connect)];
    out.extend_from_slice(&mac);
    out
}

// MARK: Gestures

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GestureRecord {
    pub device: u8,
    pub button: u8,
    pub kind: u8,
    pub action: u8,
}

/// payload: [count, (device, button, type, action) x count]
pub fn decode_gestures(p: &[u8]) -> Vec<GestureRecord> {
    let count = usize::from(p.first().copied().unwrap_or(0));
    p.get(1..)
        .unwrap_or(&[])
        .as_chunks::<4>()
        .0
        .iter()
        .take(count)
        .map(|r| GestureRecord { device: r[0], button: r[1], kind: r[2], action: r[3] })
        .collect()
}

pub fn encode_gesture(device: u8, kind: u8, action: u8) -> [u8; 5] {
    [1, device, 1, kind, action]
}
