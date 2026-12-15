use std::{error::Error, fmt};

pub const HEADER_BYTES: usize = 13;
pub const MAX_JPEG_BYTES: usize = 4 * 1024 * 1024;
pub const AUDIO_RATE: u32 = 24_000;
pub const MAX_AUDIO_BYTES: usize = AUDIO_RATE as usize * 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Kind {
    ScreenJpeg = 1,
    AudioIn = 2,
    VoiceOut = 3,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame<'a> {
    pub kind: Kind,
    pub timestamp: f64,
    pub sequence: u32,
    pub payload: &'a [u8],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    TruncatedHeader,
    UnknownKind,
    InvalidTimestamp,
    InvalidPayload,
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::TruncatedHeader => "Truncated media header",
            Self::UnknownKind => "Unknown media kind",
            Self::InvalidTimestamp => "Invalid media timestamp",
            Self::InvalidPayload => "Invalid media payload length",
        })
    }
}

impl Error for FrameError {}

impl<'a> Frame<'a> {
    fn validate(self) -> Result<(), FrameError> {
        if !self.timestamp.is_finite() || self.timestamp < 0.0 {
            return Err(FrameError::InvalidTimestamp);
        }
        let length = self.payload.len();
        if length == 0
            || match self.kind {
                Kind::ScreenJpeg => length > MAX_JPEG_BYTES,
                Kind::AudioIn | Kind::VoiceOut => length > MAX_AUDIO_BYTES || length % 2 != 0,
            }
        {
            return Err(FrameError::InvalidPayload);
        }
        Ok(())
    }

    pub fn encode(self) -> Result<Vec<u8>, FrameError> {
        self.validate()?;
        let mut bytes = Vec::with_capacity(HEADER_BYTES + self.payload.len());
        bytes.push(self.kind as u8);
        bytes.extend(self.timestamp.to_be_bytes());
        bytes.extend(self.sequence.to_be_bytes());
        bytes.extend(self.payload);
        Ok(bytes)
    }

    pub fn decode(bytes: &'a [u8]) -> Result<Self, FrameError> {
        let (header, payload) = bytes
            .split_first_chunk::<HEADER_BYTES>()
            .ok_or(FrameError::TruncatedHeader)?;
        let kind = match header[0] {
            1 => Kind::ScreenJpeg,
            2 => Kind::AudioIn,
            3 => Kind::VoiceOut,
            _ => return Err(FrameError::UnknownKind),
        };
        let timestamp = f64::from_be_bytes(header[1..9].try_into().unwrap());
        let sequence = u32::from_be_bytes(header[9..13].try_into().unwrap());
        let frame = Self {
            kind,
            timestamp,
            sequence,
            payload,
        };
        frame.validate()?;
        Ok(frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binary_header_matches_big_endian_v1_fixture() {
        let payload = [0x34, 0x12, 0xff, 0xff];
        let frame = Frame {
            kind: Kind::AudioIn,
            timestamp: 1.5,
            sequence: 258,
            payload: &payload,
        };
        let wire = [
            2, 0x3f, 0xf8, 0, 0, 0, 0, 0, 0, 0, 0, 1, 2, 0x34, 0x12, 0xff, 0xff,
        ];
        assert_eq!(frame.encode().unwrap(), wire);
        assert_eq!(Frame::decode(&wire).unwrap(), frame);
        for kind in [Kind::ScreenJpeg, Kind::VoiceOut] {
            let frame = Frame { kind, ..frame };
            assert_eq!(Frame::decode(&frame.encode().unwrap()).unwrap(), frame);
        }
    }

    #[test]
    fn rejects_malformed_and_oversized_frames() {
        let mut raw = [0; HEADER_BYTES + 2];
        assert_eq!(Frame::decode(&raw[..12]), Err(FrameError::TruncatedHeader));
        assert_eq!(Frame::decode(&raw), Err(FrameError::UnknownKind));
        raw[0] = Kind::AudioIn as u8;
        assert_eq!(
            Frame::decode(&raw[..HEADER_BYTES + 1]),
            Err(FrameError::InvalidPayload)
        );
        raw[1..9].copy_from_slice(&f64::NAN.to_be_bytes());
        assert_eq!(Frame::decode(&raw), Err(FrameError::InvalidTimestamp));
        let payload = vec![0; MAX_AUDIO_BYTES + 2];
        let frame = Frame {
            kind: Kind::VoiceOut,
            timestamp: 0.0,
            sequence: 0,
            payload: &payload,
        };
        assert_eq!(frame.encode(), Err(FrameError::InvalidPayload));
    }
}
