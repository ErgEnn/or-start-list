//! SportIdent extended protocol, without I/O.
//!
//! On the wire a frame is `02 cmd len data[len] crc_hi crc_lo 03`, the CRC taken over
//! `cmd len data`. `FF` wake-up bytes may come before it.

use crate::SiEvent;

const WAKEUP: u8 = 0xFF;
const STX: u8 = 0x02;
const ETX: u8 = 0x03;

/// Makes the station beep; the fallback when the signal command cannot be sent.
pub const ACK: [u8; 2] = [WAKEUP, 0x06];

/// Big-endian word from up to two bytes, zero-padded.
fn word(bytes: &[u8]) -> u16 {
    let mut pair = [0; 2];
    pair[..bytes.len()].copy_from_slice(bytes);
    u16::from_be_bytes(pair)
}

/// SportIdent CRC-16 (polynomial 0x8005).
pub fn crc(data: &[u8]) -> u16 {
    let mut crc = word(&data[..data.len().min(2)]);
    if data.len() <= 2 {
        return crc;
    }
    // The station's algorithm feeds one extra zero word after an even-length input.
    let pad = data.len().is_multiple_of(2).then_some(0);
    for mut val in data[2..].chunks(2).map(word).chain(pad) {
        for _ in 0..16 {
            let carry = crc & 0x8000 != 0;
            crc = (crc << 1) | (val >> 15);
            if carry {
                crc ^= 0x8005;
            }
            val <<= 1;
        }
    }
    crc
}

/// `FF 02 cmd len params crc_hi crc_lo 03`. `params` is at most 255 bytes.
pub(crate) fn command(cmd: u8, params: &[u8]) -> Vec<u8> {
    let mut frame = vec![WAKEUP, STX, cmd, params.len() as u8];
    frame.extend_from_slice(params);
    frame.extend_from_slice(&crc(&frame[2..]).to_be_bytes());
    frame.push(ETX);
    frame
}

/// Selects direct (master) mode: talk to the attached station, not one coupled to it.
pub fn set_master() -> Vec<u8> {
    command(0xF0, &[0x4D])
}

/// Makes the station beep `beeps` times.
pub fn signal(beeps: u8) -> Vec<u8> {
    command(0xF9, &[beeps])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub cmd: u8,
    pub data: Vec<u8>,
}

/// Cuts a byte stream into frames. The length byte says where a frame ends and the CRC
/// whether it is one, because `03` may also occur inside the data.
#[derive(Default)]
pub struct Framer {
    /// Empty, or starts with the `02` of a frame that is not complete yet.
    buf: Vec<u8>,
}

impl Framer {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Frame> {
        self.buf.extend_from_slice(bytes);
        let mut frames = Vec::new();
        let mut at = 0;
        loop {
            let Some(stx) = self.buf[at..].iter().position(|&b| b == STX) else {
                at = self.buf.len();
                break;
            };
            at += stx;
            let Some(&len) = self.buf.get(at + 2) else {
                break;
            };
            let end = at + 6 + usize::from(len);
            if self.buf.len() < end {
                break;
            }
            let body = &self.buf[at + 1..end - 3];
            if self.buf[end - 3..end - 1] == crc(body).to_be_bytes() && self.buf[end - 1] == ETX {
                frames.push(Frame {
                    cmd: body[0],
                    data: body[2..].to_vec(),
                });
                at = end;
            } else {
                // This `02` did not start a frame; a real one may start inside its span.
                at += 1;
            }
        }
        self.buf.drain(..at);
        frames
    }

    /// Call when the line has gone quiet. A frame still pending then will never complete,
    /// so its `02` was noise; without this it would hold back the frames after it until
    /// its claimed length had arrived.
    pub fn idle(&mut self) -> Vec<Frame> {
        let mut frames = Vec::new();
        while !self.buf.is_empty() {
            self.buf.remove(0);
            frames.extend(self.push(&[]));
        }
        frames
    }
}

/// Card number from the four card bytes of a frame.
pub fn card_number(bytes: [u8; 4]) -> u32 {
    let number = u32::from_be_bytes(bytes);
    if number >= 500_000 {
        return number;
    }
    // SI5: a series byte and a 16-bit number; series 0 and 1 are not printed on the card.
    let (series, low) = (number >> 16, number & 0xFFFF);
    if series < 2 {
        low
    } else {
        series * 100_000 + low
    }
}

/// The event a station frame stands for, if any.
pub fn decode(frame: &Frame) -> Option<SiEvent> {
    if frame.cmd == 0xE7 {
        return Some(SiEvent::CardRemoved);
    }
    // Two bytes of station code, then the card bytes.
    let &[_, _, b0, b1, b2, b3, ..] = frame.data.as_slice() else {
        return None;
    };
    let number = match frame.cmd {
        0xE5 | 0xD3 => card_number([b0, b1, b2, b3]),
        // SI6 and SI8+: the number is the low three bytes; the first holds the card type.
        0xE6 | 0xE8 => card_number([0, b1, b2, b3]),
        _ => return None,
    };
    (number != 0).then_some(SiEvent::Card(number))
}

#[cfg(test)]
mod tests {
    use proptest::collection::vec;
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn card_numbers() {
        // vector 34
        assert_eq!(card_number([0x00, 0x00, 0x30, 0x39]), 12_345);
        assert_eq!(card_number([0x00, 0x02, 0x04, 0xD2]), 201_234);
        assert_eq!(card_number([0x00, 0x0F, 0x42, 0x40]), 1_000_000);
        assert_eq!(card_number([0x01, 0x02, 0x03, 0x04]), 0x0102_0304);
    }

    #[test]
    fn crc_values() {
        // vector 35
        assert_eq!(crc(&[]), 0x0000);
        assert_eq!(crc(&[0x01]), 0x0100);
        assert_eq!(crc(&[0x12, 0x34]), 0x1234);
        assert_eq!(crc(&[0x12, 0x34, 0x56]), 0xBABB);
        assert_eq!(crc(&[0x12, 0x34, 0x56, 0x78]), 0x1E83);
    }

    #[test]
    fn commands() {
        // vector 36; CRC bytes from the old implementation
        assert_eq!(
            set_master(),
            [0xFF, 0x02, 0xF0, 0x01, 0x4D, 0x6D, 0x0A, 0x03]
        );
        assert_eq!(signal(1), [0xFF, 0x02, 0xF9, 0x01, 0x01, 0x17, 0x0A, 0x03]);
        assert_eq!(ACK, [0xFF, 0x06]);
    }

    #[test]
    fn station_code_three_is_not_the_end_of_the_frame() {
        // vector 37
        let wire = [
            0x02, 0xE8, 0x06, 0x00, 0x03, 0x0F, 0x12, 0x34, 0x56, 0xF0, 0x20, 0x03,
        ];
        let frames = Framer::default().push(&wire);
        assert_eq!(frames.len(), 1);
        assert_eq!(decode(&frames[0]), Some(SiEvent::Card(1_193_046)));
    }

    #[test]
    fn decodes_by_command() {
        let frame = |cmd, card: [u8; 4]| Frame {
            cmd,
            data: [&[0, 31][..], &card].concat(),
        };
        let card = |n| Some(SiEvent::Card(n));
        assert_eq!(decode(&frame(0xE5, [0, 2, 0x04, 0xD2])), card(201_234));
        assert_eq!(decode(&frame(0xD3, [0, 0, 0x30, 0x39])), card(12_345));
        assert_eq!(decode(&frame(0xE6, [0, 0x0C, 0x35, 0x00])), card(800_000));
        assert_eq!(
            decode(&frame(0xE8, [0x0F, 0x7A, 0x12, 0x00])),
            card(8_000_000)
        );
        assert_eq!(
            decode(&frame(0xE7, [0, 2, 0x04, 0xD2])),
            Some(SiEvent::CardRemoved)
        );
        assert_eq!(decode(&frame(0xE5, [0, 0, 0, 0])), None);
        assert_eq!(decode(&frame(0xF0, [0x4D, 0, 0, 0])), None);
        assert_eq!(
            decode(&Frame {
                cmd: 0xE8,
                data: vec![0, 31, 0x0F]
            }),
            None
        );
    }

    #[test]
    fn bad_crc_is_dropped_and_the_next_frame_found() {
        let good = command(0xE7, &[0, 31, 0, 0, 0x30, 0x39]);
        let mut bad = good.clone();
        bad[8] ^= 1;
        let frames = Framer::default().push(&[bad, good].concat());
        assert_eq!(
            frames,
            [Frame {
                cmd: 0xE7,
                data: vec![0, 31, 0, 0, 0x30, 0x39]
            }]
        );
    }

    #[test]
    fn idle_releases_a_frame_held_behind_a_stray_start_byte() {
        let frame = command(0xE5, &[0, 31, 0, 0, 0x30, 0x39]);
        let mut framer = Framer::default();
        // The stray 02 claims 200 data bytes.
        assert_eq!(framer.push(&[&[0x02, 0xE5, 200][..], &frame].concat()), []);
        assert_eq!(framer.idle().len(), 1);
        assert_eq!(framer.push(&frame).len(), 1);
    }

    fn frame() -> impl Strategy<Value = Frame> {
        (any::<u8>(), vec(any::<u8>(), 0..40)).prop_map(|(cmd, data)| Frame { cmd, data })
    }

    fn wire(frame: Frame) -> Vec<u8> {
        command(frame.cmd, &frame.data)
    }

    proptest! {
        #[test]
        fn any_chunking_yields_the_same_frames(
            parts in vec(prop_oneof![vec(any::<u8>(), 0..20), frame().prop_map(wire)], 0..8),
            cuts in vec(any::<prop::sample::Index>(), 0..12),
        ) {
            let stream = parts.concat();
            let mut cuts: Vec<usize> = cuts.iter().map(|cut| cut.index(stream.len() + 1)).collect();
            cuts.push(stream.len());
            cuts.sort_unstable();

            let mut framer = Framer::default();
            let mut chunked = Vec::new();
            let mut from = 0;
            for to in cuts {
                chunked.extend(framer.push(&stream[from..to]));
                from = to;
            }
            prop_assert_eq!(chunked, Framer::default().push(&stream));
        }

        // Garbage without 02: one with it can pose as a frame start, which `idle` handles.
        #[test]
        fn garbage_between_frames_is_skipped(
            parts in vec((vec(any::<u8>().prop_filter("not STX", |&b| b != STX), 0..20), frame()), 0..8),
        ) {
            let mut stream = Vec::new();
            let mut frames = Vec::new();
            for (garbage, frame) in parts {
                stream.extend(garbage);
                stream.extend(wire(frame.clone()));
                frames.push(frame);
            }
            prop_assert_eq!(Framer::default().push(&stream), frames);
        }
    }
}
