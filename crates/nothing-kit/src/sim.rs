//! Pretend earbuds that answer the real protocol. Used by the tests and by the
//! app's `--demo` mode, so the whole app runs without hardware.

use crate::codec::*;
use crate::frame::{self, FrameParser};
use crate::models::{Capabilities, EqStyle};

pub struct SimEarbuds {
    parser: FrameParser,
    caps: Capabilities,
    noise: [u8; 3],
    bass: [u8; 2],
    in_ear: u8,
    low_latency: u8,
    personal: u8,
    spatial: [u8; 2],
    preset: u8,
    custom_eq: Vec<u8>,
    dual: u8,
    devices: Vec<DualDevice>,
    gestures: Vec<GestureRecord>,
    /// (part, level | 0x80 charging)
    pub battery: Vec<(u8, u8)>,
}

/// Bytes the earbuds send, and how many milliseconds from now.
pub type Reply = (u64, Vec<u8>);

impl SimEarbuds {
    pub fn new(name: &str) -> Self {
        let device = |mac, name: &str, is_self, connected| DualDevice { mac, name: name.into(), is_self, connected };
        let gestures = [(2, 2), (3, 9), (7, 22), (9, 18)];
        let caps = Capabilities::for_name(name);
        Self {
            parser: FrameParser::default(),
            noise: encode_noise(Noise::Anc(AncStrength::Mid)),
            bass: encode_bass(Bass { enabled: true, level: if caps.bass_steps == 3 { 2 } else { 3 } }, caps.bass_steps),
            in_ear: 1,
            low_latency: 2,
            personal: 0,
            spatial: [0, 0],
            preset: caps.eq.presets.first().map_or(0, |p| p.id),
            custom_eq: encode_custom_eq(CustomEq { bass: 3, mid: -1, treble: 2 }, caps.eq.treble_hz),
            dual: 1,
            devices: vec![
                device([2, 0, 0, 0, 0, 1], "Windows PC", true, true),
                device([2, 0, 0, 0, 0, 2], "Phone (1)", false, true),
                device([2, 0, 0, 0, 0, 3], "Living Room TV", false, false),
            ],
            gestures: [2, 3]
                .into_iter()
                .flat_map(|device| gestures.map(|(kind, action)| GestureRecord { device, button: 1, kind, action }))
                .collect(),
            battery: if caps.ring == RingStyle::Headphone {
                vec![(6, 82)]
            } else {
                vec![(2, 82), (3, 79 | 0x80), (4, 54)]
            },
            caps,
        }
    }

    pub fn battery_report(&self) -> Vec<u8> {
        let mut p = vec![self.battery.len() as u8];
        p.extend(self.battery.iter().flat_map(|(part, level)| [*part, *level]));
        frame::encode(0xE001, &p, 0)
    }

    pub fn receive(&mut self, bytes: &[u8]) -> Vec<Reply> {
        let mut replies = Vec::new();
        for f in self.parser.push(bytes) {
            if let Some((delay, command, payload)) = self.answer(f.command, &f.payload) {
                replies.push((delay, frame::encode(command, &payload, f.operation_id)));
            }
        }
        replies
    }

    fn answer(&mut self, command: u16, p: &[u8]) -> Option<(u64, u16, Vec<u8>)> {
        let first = p.first().copied().unwrap_or(0);
        let value = match command {
            cmd::GET_BATTERY => {
                let report = self.battery_report();
                report[8..report.len() - 2].to_vec()
            }
            cmd::GET_NOISE => self.noise.to_vec(),
            cmd::GET_BASS => self.bass.to_vec(),
            cmd::GET_IN_EAR => vec![1, 1, self.in_ear],
            cmd::GET_LOW_LATENCY => vec![self.low_latency, 0],
            cmd::GET_FIRMWARE => b"1.0.3.124".to_vec(),
            cmd::GET_SERIAL => b"2,1,demo\n2,4,DEMO12345678\n".to_vec(),
            cmd::GET_EQ if self.caps.eq.style == EqStyle::Eq => vec![self.preset, 0],
            cmd::GET_LISTENING_MODE if self.caps.eq.style == EqStyle::Listening => vec![self.preset, 0],
            cmd::GET_CUSTOM_EQ => self.custom_eq.clone(),
            cmd::GET_SPATIAL => self.spatial.to_vec(),
            cmd::GET_DUAL_ENABLE => vec![self.dual],
            cmd::GET_MIMI | cmd::GET_AUDIODO => vec![self.personal],
            cmd::GET_DUAL_LIST => {
                // Two devices per page, like a long list on real earbuds.
                let page: Vec<_> = self.devices.iter().skip(first.into()).take(2).collect();
                let mut out = vec![0, 0, page.len() as u8];
                for d in page {
                    out.push(u8::from(d.is_self) << 4 | u8::from(d.connected));
                    out.extend(d.mac);
                    out.push(d.name.len() as u8);
                    out.extend(d.name.bytes());
                }
                out
            }
            cmd::GET_GESTURES => {
                let mut out = vec![self.gestures.len() as u8];
                out.extend(self.gestures.iter().flat_map(|g| [g.device, g.button, g.kind, g.action]));
                out
            }
            cmd::START_EAR_TIP_TEST => return Some((5_500, 0xE00D, vec![0, 1])),
            cmd::SET_DUAL_CONNECT => {
                let device = self.devices.iter_mut().find(|d| p.get(1..7) == Some(&d.mac[..]))?;
                device.connected = first == 1;
                return Some((900, 0xE00E, p.to_vec()));
            }
            _ => {
                self.store(command, p);
                return None;
            }
        };
        Some((30, command & 0x0FFF | 0x4000, value))
    }

    fn store(&mut self, command: u16, p: &[u8]) {
        match (command, p) {
            (cmd::SET_NOISE, &[a, b, c]) => self.noise = [a, b, c],
            (cmd::SET_BASS, &[a, b]) => self.bass = [a, b],
            (cmd::SET_IN_EAR, &[_, _, on]) => self.in_ear = on,
            (cmd::SET_LOW_LATENCY, &[on, _]) => self.low_latency = on,
            (cmd::SET_MIMI | cmd::SET_AUDIODO, &[on]) => self.personal = on,
            (cmd::SET_SPATIAL, &[a, b]) => self.spatial = [a, b],
            (cmd::SET_EQ | cmd::SET_LISTENING_MODE, &[id, _]) => self.preset = id,
            (cmd::SET_CUSTOM_EQ, eq) => self.custom_eq = eq.to_vec(),
            (cmd::SET_DUAL_ENABLE, &[on]) => self.dual = on,
            (cmd::SET_GESTURE, &[_, device, _, kind, action]) => {
                for g in self.gestures.iter_mut().filter(|g| g.device == device && g.kind == kind) {
                    g.action = action;
                }
            }
            _ => {}
        }
    }
}
