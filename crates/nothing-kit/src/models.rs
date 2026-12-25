//! Per-model capabilities, matched on the name the earbuds advertise.
//! Data referenced from ear-web; ear tip support from nikiomori/nothing-x-macos.

use crate::codec::{AncStrength, RingStyle, SpatialMode};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EqPreset {
    pub id: u8,
    pub label: &'static str,
}

/// Which command family sets the preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EqStyle {
    Eq,
    Listening,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EqCapabilities {
    pub style: EqStyle,
    pub presets: Vec<EqPreset>,
    /// Preset that turns on the 3-band custom EQ.
    pub custom_id: Option<u8>,
    pub treble_hz: u16,
}

#[derive(Debug, Clone, Copy)]
enum EqProfile {
    Nothing,
    NothingNoCustom,
    Cmf,
    CmfNoDirac,
    CmfDirac7,
}

impl EqProfile {
    fn capabilities(self, treble_hz: u16) -> EqCapabilities {
        let p = |id, label| EqPreset { id, label };
        let nothing = [p(0, "Balanced"), p(3, "More Bass"), p(2, "More Treble"), p(1, "Voice")];
        let cmf = [p(3, "Pop"), p(1, "Rock"), p(5, "Classical"), p(2, "Electronic"), p(4, "Vocals")];
        let dirac = |id| p(id, "Dirac Opteo");
        let (style, mut presets, custom_id) = match self {
            Self::Nothing => (EqStyle::Eq, nothing.to_vec(), Some(5)),
            Self::NothingNoCustom => (EqStyle::Eq, nothing.to_vec(), None),
            Self::Cmf => (EqStyle::Listening, [&[dirac(0)][..], &cmf].concat(), Some(6)),
            Self::CmfNoDirac => (EqStyle::Listening, cmf.to_vec(), Some(6)),
            Self::CmfDirac7 => (EqStyle::Listening, [&[dirac(7)][..], &cmf].concat(), Some(6)),
        };
        presets.extend(custom_id.map(|id| p(id, "Custom")));
        EqCapabilities { style, presets, custom_id, treble_hz }
    }
}

// MARK: Gestures

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    pub fn label(self) -> &'static str {
        match self {
            Self::Left => "Left",
            Self::Right => "Right",
        }
    }

    pub fn wire(self) -> u8 {
        match self {
            Self::Left => 2,
            Self::Right => 3,
        }
    }

    pub fn from_wire(device: u8) -> Option<Self> {
        match device {
            2 => Some(Self::Left),
            3 => Some(Self::Right),
            _ => None,
        }
    }
}

/// "Noise Control" is one choice in the UI but several codes on the wire,
/// depending on which modes tap-and-hold cycles through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GestureChoice {
    Action(u8),
    NoiseControl,
}

impl GestureChoice {
    pub fn from_code(code: u8) -> Self {
        if NoiseCycle::from_code(code).is_some() {
            Self::NoiseControl
        } else {
            Self::Action(code)
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct GestureSlot {
    pub label: &'static str,
    /// Gesture type on the wire; also identifies the slot.
    pub kind: u8,
    pub actions: &'static [(GestureChoice, &'static str)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoiseCycle {
    pub anc: bool,
    pub transparency: bool,
    pub off: bool,
}

impl NoiseCycle {
    pub const DEFAULT_CODE: u8 = 22;

    pub fn from_code(code: u8) -> Option<Self> {
        let (anc, transparency, off) = match code {
            10 => (true, true, true),
            20 => (false, true, true),
            21 => (true, false, true),
            22 => (true, true, false),
            _ => return None,
        };
        Some(Self { anc, transparency, off })
    }

    /// None when fewer than two modes are on.
    pub fn code(self) -> Option<u8> {
        [10, 20, 21, 22].into_iter().find(|c| Self::from_code(*c) == Some(self))
    }
}

const PLAY_PAUSE: (GestureChoice, &str) = (GestureChoice::Action(2), "Play/Pause");
const SKIP_BACK: (GestureChoice, &str) = (GestureChoice::Action(8), "Skip Back");
const SKIP_FORWARD: (GestureChoice, &str) = (GestureChoice::Action(9), "Skip Forward");
const ASSISTANT: (GestureChoice, &str) = (GestureChoice::Action(11), "Voice Assistant");
const VOLUME_UP: (GestureChoice, &str) = (GestureChoice::Action(18), "Volume Up");
const VOLUME_DOWN: (GestureChoice, &str) = (GestureChoice::Action(19), "Volume Down");
const NOISE: (GestureChoice, &str) = (GestureChoice::NoiseControl, "Noise Control");
const NO_ACTION: (GestureChoice, &str) = (GestureChoice::Action(1), "Off");

/// Tap gestures on CMF buds.
pub static CMF_TAP: [GestureSlot; 4] = [
    GestureSlot { label: "Double Tap", kind: 2, actions: &[PLAY_PAUSE, SKIP_BACK, SKIP_FORWARD, ASSISTANT, NO_ACTION] },
    GestureSlot { label: "Triple Tap", kind: 3, actions: &[SKIP_BACK, SKIP_FORWARD, ASSISTANT, NO_ACTION] },
    GestureSlot { label: "Tap & Hold", kind: 7, actions: &[NOISE, ASSISTANT, NO_ACTION] },
    GestureSlot { label: "Double Tap & Hold", kind: 9, actions: &[VOLUME_UP, VOLUME_DOWN, ASSISTANT, NO_ACTION] },
];

// MARK: Models

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PersonalSound {
    Mimi,
    Audiodo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Capabilities {
    pub transparency: bool,
    /// Intensities in display order, Adaptive last; empty when there's no choice.
    pub strengths: Vec<AncStrength>,
    /// 5, 3 (lowest step is off) or 0 (no Bass Enhance).
    pub bass_steps: u8,
    pub in_ear: bool,
    pub low_latency: bool,
    pub ring: RingStyle,
    pub eq: EqCapabilities,
    pub spatial: Vec<SpatialMode>,
    pub dual: bool,
    /// Switching dual connection restarts the earbuds.
    pub dual_restarts: bool,
    pub personal_sound: Option<PersonalSound>,
    pub gestures: &'static [GestureSlot],
    pub ear_tip_test: bool,
}

impl Capabilities {
    /// Before a device connects.
    pub fn none() -> Self {
        Self {
            transparency: true,
            strengths: Vec::new(),
            bass_steps: 0,
            in_ear: false,
            low_latency: false,
            ring: RingStyle::Buds,
            eq: EqCapabilities { style: EqStyle::Eq, presets: Vec::new(), custom_id: None, treble_hz: 3400 },
            spatial: Vec::new(),
            dual: false,
            dual_restarts: false,
            personal_sound: None,
            gestures: &[],
            ear_tip_test: false,
        }
    }

    /// Highest Bass Enhance level the UI offers while it's on.
    pub fn bass_levels(&self) -> u8 {
        match self.bass_steps {
            3 => 2,
            5 => 5,
            _ => 0,
        }
    }

    pub fn for_name(name: &str) -> Self {
        find(name).unwrap_or(&FALLBACK).capabilities()
    }

    /// True when the name matches a known model rather than the fallback.
    pub fn is_recognized(name: &str) -> bool {
        find(name).is_some()
    }

    /// A known model, or a name that says Nothing or CMF.
    pub fn looks_like_earbuds(name: &str) -> bool {
        let lower = name.to_lowercase();
        Self::is_recognized(name) || lower.contains("nothing") || lower.contains("cmf")
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Dual {
    Yes,
    Restart,
    No,
}

struct Model {
    name: &'static str,
    /// Noise control capability bits.
    anc: u8,
    bass: u8,
    in_ear: bool,
    ring: RingStyle,
    eq: EqProfile,
    treble: u16,
    /// Spatial audio capability mask.
    spatial: u8,
    dual: Dual,
    sound: Option<PersonalSound>,
    taps: bool,
    tips: bool,
}

const FULL: u8 = 63;
const STRENGTH_MID: u8 = 0x02; // adds Mid
const STRENGTH_BASE: u8 = 0x04; // Low / High
const ADAPTIVE: u8 = 0x08;
const TRANSPARENCY: u8 = 0x10;

impl Model {
    fn capabilities(&self) -> Capabilities {
        let mut strengths = Vec::new();
        if self.anc & STRENGTH_BASE != 0 {
            strengths.push(AncStrength::Low);
            if self.anc & STRENGTH_MID != 0 {
                strengths.push(AncStrength::Mid);
            }
            strengths.push(AncStrength::High);
            if self.anc & ADAPTIVE != 0 {
                strengths.push(AncStrength::Adaptive);
            }
        }
        Capabilities {
            transparency: self.anc & TRANSPARENCY != 0,
            strengths,
            bass_steps: self.bass,
            in_ear: self.in_ear,
            low_latency: true, // every supported model has it
            ring: self.ring,
            eq: self.eq.capabilities(self.treble),
            spatial: SpatialMode::from_mask(self.spatial),
            dual: self.dual != Dual::No,
            dual_restarts: self.dual == Dual::Restart,
            personal_sound: self.sound,
            gestures: if self.taps { &CMF_TAP } else { &[] },
            ear_tip_test: self.tips,
        }
    }
}

/// Unknown or renamed device: assume what current earbuds support.
const FALLBACK: Model = Model {
    name: "",
    anc: FULL,
    bass: 5,
    in_ear: true,
    ring: RingStyle::Buds,
    eq: EqProfile::Nothing,
    treble: 3400,
    spatial: 0,
    dual: Dual::Yes,
    sound: None,
    taps: false,
    tips: false,
};

use EqProfile as Eq_;
use PersonalSound::{Audiodo, Mimi};
use RingStyle::{Buds, Headphone, Single};

// Some names cover two hardware revisions with different bass steps; the
// controller corrects those from the first bass report.
#[rustfmt::skip]
static MODELS: [Model; 20] = [
    Model { name: "Nothing Headphone (1) Pro", bass: 0, ring: Headphone, treble: 3500, spatial: 7, sound: Some(Audiodo), ..FALLBACK },
    Model { name: "Nothing Headphone (1)", ring: Headphone, treble: 3500, spatial: 7, sound: Some(Audiodo), ..FALLBACK },
    Model { name: "Nothing Headphone (a)", bass: 3, in_ear: false, ring: Headphone, treble: 3500, spatial: 28, ..FALLBACK },
    Model { name: "Nothing Ear (open)", bass: 0, in_ear: false, ..FALLBACK },
    Model { name: "CMF Headphone Pro", bass: 0, in_ear: false, ring: Headphone, eq: Eq_::CmfNoDirac, treble: 3500, spatial: 28, sound: Some(Audiodo), ..FALLBACK },
    Model { name: "CMF Buds 2 Plus", eq: Eq_::CmfNoDirac, treble: 6900, spatial: 6, sound: Some(Audiodo), taps: true, tips: true, ..FALLBACK },
    Model { name: "CMF Buds Pro 2", eq: Eq_::Cmf, treble: 6900, spatial: 6, dual: Dual::Restart, taps: true, tips: true, ..FALLBACK },
    Model { name: "Nothing Ear (3a)", bass: 0, spatial: 6, ..FALLBACK },
    Model { name: "Nothing Ear (a)", tips: true, ..FALLBACK },
    Model { name: "Nothing Ear (3)", spatial: 6, sound: Some(Audiodo), tips: true, ..FALLBACK },
    Model { name: "Nothing ear (1)", anc: 53, bass: 0, ring: Single, eq: Eq_::NothingNoCustom, dual: Dual::No, ..FALLBACK },
    Model { name: "CMF Clip Pro", bass: 3, in_ear: false, eq: Eq_::CmfNoDirac, spatial: 6, ..FALLBACK },
    Model { name: "Neckband Pro", in_ear: false, ring: Headphone, treble: 6900, spatial: 6, dual: Dual::Restart, ..FALLBACK },
    Model { name: "Ear (Stick)", anc: 33, bass: 0, treble: 3500, dual: Dual::No, ..FALLBACK },
    Model { name: "CMF Buds 2a", anc: 49, in_ear: false, eq: Eq_::CmfDirac7, treble: 6900, ..FALLBACK },
    Model { name: "CMF Buds 2", eq: Eq_::Cmf, treble: 6900, spatial: 6, taps: true, tips: true, ..FALLBACK },
    Model { name: "Nothing Ear", sound: Some(Mimi), tips: true, ..FALLBACK },
    Model { name: "CMF Buds", anc: 49, eq: Eq_::Cmf, treble: 6900, dual: Dual::Restart, ring: Buds, ..FALLBACK },
    Model { name: "Buds Pro", anc: 55, bass: 0, dual: Dual::No, ..FALLBACK },
    Model { name: "Ear (2)", bass: 0, dual: Dual::Restart, sound: Some(Mimi), tips: true, ..FALLBACK },
];

/// Longest match wins: "CMF Buds 2 Plus" before "CMF Buds".
fn find(name: &str) -> Option<&'static Model> {
    let lower = name.to_lowercase();
    MODELS.iter().filter(|m| lower.contains(&m.name.to_lowercase())).max_by_key(|m| m.name.len())
}
