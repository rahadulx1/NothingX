//! Packet framing. Layout:
//!   [0] 0x55  [1..2] flags (0x60 0x01 when sending)  [3..4] command, LE
//!   [5] payload length  [6] reserved  [7] operation id  [8..] payload
//!   last two bytes: CRC-16/MODBUS, LE (present when flag bit 0x20 is set)

const START: u8 = 0x55;
const HEADER: usize = 8;
const FLAG_CRC: u8 = 0x20;

pub fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0xFFFF, |mut crc, b| {
        crc ^= u16::from(*b);
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
        crc
    })
}

pub fn encode(command: u16, payload: &[u8], operation_id: u8) -> Vec<u8> {
    let [lo, hi] = command.to_le_bytes();
    let mut out = vec![START, 0x60, 0x01, lo, hi, payload.len() as u8, 0, operation_id];
    out.extend_from_slice(payload);
    let crc = crc16(&out);
    out.extend_from_slice(&crc.to_le_bytes());
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub command: u16,
    pub operation_id: u8,
    pub payload: Vec<u8>,
}

/// Turns an arbitrary byte stream into frames.
#[derive(Default)]
pub struct FrameParser {
    buffer: Vec<u8>,
}

impl FrameParser {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<Frame> {
        self.buffer.extend_from_slice(chunk);
        let mut frames = Vec::new();
        loop {
            let Some(start) = self.buffer.iter().position(|b| *b == START) else {
                self.buffer.clear();
                break;
            };
            self.buffer.drain(..start);
            if self.buffer.len() < HEADER {
                break;
            }
            let body = HEADER + usize::from(self.buffer[5]);
            let expects_crc = self.buffer[1] & FLAG_CRC != 0;
            if self.buffer.len() < body + if expects_crc { 2 } else { 0 } {
                break;
            }
            let mut length = body;
            if let Some(crc) = self.buffer.get(body..body + 2) {
                // Lenient like the Mac app: a frame with a bad CRC is still used,
                // but its CRC bytes aren't assumed to belong to it.
                if u16::from_le_bytes([crc[0], crc[1]]) == crc16(&self.buffer[..body]) {
                    length += 2;
                }
            }
            frames.push(Frame {
                command: u16::from_le_bytes([self.buffer[3], self.buffer[4]]),
                operation_id: self.buffer[7],
                payload: self.buffer[HEADER..body].to_vec(),
            });
            self.buffer.drain(..length);
        }
        frames
    }

    pub fn reset(&mut self) {
        self.buffer.clear();
    }
}
