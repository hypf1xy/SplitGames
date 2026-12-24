//! 16-byte big-endian Unix socket framing protocol for `UserspaceRelay`.

use std::io::{self, Read, Write};

pub const PROTO_VERSION: u8 = 1;
pub const HEADER_LEN: usize = 16;
pub const MAX_PAYLOAD_LEN: usize = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum MsgType {
    RegisterSlot = 1,
    UdpBroadcast = 2,
    UdpUnicast = 3,
    Heartbeat = 4,
}

impl TryFrom<u8> for MsgType {
    type Error = ProtocolError;

    fn try_from(value: u8) -> Result<Self, Self::Error> {
        match value {
            1 => Ok(Self::RegisterSlot),
            2 => Ok(Self::UdpBroadcast),
            3 => Ok(Self::UdpUnicast),
            4 => Ok(Self::Heartbeat),
            other => Err(ProtocolError::UnknownMsgType(other)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayFrame {
    pub msg_type: MsgType,
    pub slot_id: u8,
    pub dst_ipv4: [u8; 4],
    pub dst_port: u16,
    pub src_port: u16,
    pub payload: Vec<u8>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ProtocolError {
    #[error("Çerçeve başlığı eksik (beklenen >= {HEADER_LEN}, bulunan {0})")]
    TruncatedHeader(usize),
    #[error("Desteklenmeyen protokol sürümü: {0}")]
    UnsupportedVersion(u8),
    #[error("Bilinmeyen msg_type: {0}")]
    UnknownMsgType(u8),
    #[error("Payload MAX_PAYLOAD_LEN ({MAX_PAYLOAD_LEN}) sınırını aştı: {0}")]
    PayloadTooLarge(usize),
    #[error("Çerçeve payload uzunluğu eksik (beklenen {expected}, bulunan {actual})")]
    TruncatedPayload { expected: usize, actual: usize },
    #[error("Geçersiz flags/reserved başlık alanı (flags={flags:#04x}, reserved={reserved:#06x})")]
    InvalidHeaderReserved { flags: u8, reserved: u16 },
    #[error("Çerçeve sonunda fazladan {0} bayt var")]
    TrailingBytes(usize),
}

#[derive(Debug, thiserror::Error)]
pub enum FrameIoError {
    #[error(transparent)]
    Protocol(#[from] ProtocolError),
    #[error("G/Ç hatası: {0}")]
    Io(#[from] io::Error),
}

impl RelayFrame {
    pub fn encode(&self) -> Result<Vec<u8>, ProtocolError> {
        if self.payload.len() > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge(self.payload.len()));
        }
        let mut buf = Vec::with_capacity(HEADER_LEN + self.payload.len());
        buf.push(PROTO_VERSION);
        buf.push(self.msg_type as u8);
        buf.push(self.slot_id);
        buf.push(0); // flags
        buf.extend_from_slice(&self.dst_ipv4);
        buf.extend_from_slice(&self.dst_port.to_be_bytes());
        buf.extend_from_slice(&self.src_port.to_be_bytes());
        buf.extend_from_slice(&(self.payload.len() as u16).to_be_bytes());
        buf.extend_from_slice(&0u16.to_be_bytes()); // reserved
        buf.extend_from_slice(&self.payload);
        Ok(buf)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self, ProtocolError> {
        if bytes.len() < HEADER_LEN {
            return Err(ProtocolError::TruncatedHeader(bytes.len()));
        }
        if bytes[0] != PROTO_VERSION {
            return Err(ProtocolError::UnsupportedVersion(bytes[0]));
        }
        let msg_type = MsgType::try_from(bytes[1])?;
        let slot_id = bytes[2];
        let flags = bytes[3];
        let reserved = u16::from_be_bytes([bytes[14], bytes[15]]);
        if flags != 0 || reserved != 0 {
            return Err(ProtocolError::InvalidHeaderReserved { flags, reserved });
        }
        let dst_ipv4 = [bytes[4], bytes[5], bytes[6], bytes[7]];
        let dst_port = u16::from_be_bytes([bytes[8], bytes[9]]);
        let src_port = u16::from_be_bytes([bytes[10], bytes[11]]);
        let payload_len = u16::from_be_bytes([bytes[12], bytes[13]]) as usize;
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(ProtocolError::PayloadTooLarge(payload_len));
        }
        let actual_payload = bytes.len() - HEADER_LEN;
        if actual_payload < payload_len {
            return Err(ProtocolError::TruncatedPayload {
                expected: payload_len,
                actual: actual_payload,
            });
        }
        if actual_payload > payload_len {
            return Err(ProtocolError::TrailingBytes(actual_payload - payload_len));
        }
        Ok(Self {
            msg_type,
            slot_id,
            dst_ipv4,
            dst_port,
            src_port,
            payload: bytes[HEADER_LEN..HEADER_LEN + payload_len].to_vec(),
        })
    }
}

/// Writes one encoded frame to a stream.
pub fn write_frame<W: Write>(writer: &mut W, frame: &RelayFrame) -> Result<(), FrameIoError> {
    let encoded = frame.encode()?;
    writer.write_all(&encoded)?;
    Ok(())
}

/// Reads one frame from a stream. Returns `Ok(None)` on clean EOF at a frame boundary.
pub fn read_frame<R: Read>(reader: &mut R) -> Result<Option<RelayFrame>, FrameIoError> {
    let mut header = [0u8; HEADER_LEN];
    let mut read = 0usize;
    while read < HEADER_LEN {
        match reader.read(&mut header[read..]) {
            Ok(0) => {
                if read == 0 {
                    return Ok(None);
                }
                return Err(FrameIoError::Protocol(ProtocolError::TruncatedHeader(read)));
            }
            Ok(n) => read += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(FrameIoError::Io(e)),
        }
    }

    if header[0] != PROTO_VERSION {
        return Err(FrameIoError::Protocol(ProtocolError::UnsupportedVersion(
            header[0],
        )));
    }
    let msg_type = MsgType::try_from(header[1])?;
    let flags = header[3];
    let reserved = u16::from_be_bytes([header[14], header[15]]);
    if flags != 0 || reserved != 0 {
        return Err(FrameIoError::Protocol(
            ProtocolError::InvalidHeaderReserved { flags, reserved },
        ));
    }
    let payload_len = u16::from_be_bytes([header[12], header[13]]) as usize;
    if payload_len > MAX_PAYLOAD_LEN {
        return Err(FrameIoError::Protocol(ProtocolError::PayloadTooLarge(
            payload_len,
        )));
    }

    let mut payload = vec![0u8; payload_len];
    let mut read_payload = 0usize;
    while read_payload < payload_len {
        match reader.read(&mut payload[read_payload..]) {
            Ok(0) => {
                return Err(FrameIoError::Protocol(ProtocolError::TruncatedPayload {
                    expected: payload_len,
                    actual: read_payload,
                }));
            }
            Ok(n) => read_payload += n,
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(FrameIoError::Io(e)),
        }
    }

    Ok(Some(RelayFrame {
        msg_type,
        slot_id: header[2],
        dst_ipv4: [header[4], header[5], header[6], header[7]],
        dst_port: u16::from_be_bytes([header[8], header[9]]),
        src_port: u16::from_be_bytes([header[10], header[11]]),
        payload,
    }))
}

#[derive(Debug)]
pub enum ReadStatus {
    Frame(RelayFrame),
    WouldBlock,
    Eof,
}

/// Durumlu cerceve okuyucu: header veya payload ortasinda WouldBlock/TimedOut gelirse
/// okunan byte'lari kaybetmeden bir sonraki cagirda kaldigi yerden devam eder.
#[derive(Debug, Default)]
pub struct FrameReader {
    header: [u8; HEADER_LEN],
    hdr_pos: usize,
    payload: Vec<u8>,
    payload_pos: usize,
    pending_msg: Option<(MsgType, usize)>,
}

impl FrameReader {
    #[must_use]
    pub fn has_partial_frame(&self) -> bool {
        self.hdr_pos > 0 || self.pending_msg.is_some()
    }

    fn reset(&mut self) {
        self.hdr_pos = 0;
        self.payload.clear();
        self.payload_pos = 0;
        self.pending_msg = None;
    }

    pub fn poll_frame<R: Read>(&mut self, reader: &mut R) -> Result<ReadStatus, FrameIoError> {
        while self.hdr_pos < HEADER_LEN {
            match reader.read(&mut self.header[self.hdr_pos..]) {
                Ok(0) => {
                    if self.hdr_pos == 0 {
                        return Ok(ReadStatus::Eof);
                    }
                    let got = self.hdr_pos;
                    self.reset();
                    return Err(FrameIoError::Protocol(ProtocolError::TruncatedHeader(got)));
                }
                Ok(n) => self.hdr_pos += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    return Ok(ReadStatus::WouldBlock);
                }
                Err(e) => {
                    self.reset();
                    return Err(FrameIoError::Io(e));
                }
            }
        }

        let (msg_type, payload_len) = match self.pending_msg {
            Some(v) => v,
            None => {
                if self.header[0] != PROTO_VERSION {
                    let v = self.header[0];
                    self.reset();
                    return Err(FrameIoError::Protocol(ProtocolError::UnsupportedVersion(v)));
                }
                let msg_type = match MsgType::try_from(self.header[1]) {
                    Ok(m) => m,
                    Err(e) => {
                        self.reset();
                        return Err(e.into());
                    }
                };
                let flags = self.header[3];
                let reserved = u16::from_be_bytes([self.header[14], self.header[15]]);
                if flags != 0 || reserved != 0 {
                    self.reset();
                    return Err(FrameIoError::Protocol(
                        ProtocolError::InvalidHeaderReserved { flags, reserved },
                    ));
                }
                let payload_len = u16::from_be_bytes([self.header[12], self.header[13]]) as usize;
                if payload_len > MAX_PAYLOAD_LEN {
                    self.reset();
                    return Err(FrameIoError::Protocol(ProtocolError::PayloadTooLarge(
                        payload_len,
                    )));
                }
                self.payload.resize(payload_len, 0);
                self.payload_pos = 0;
                self.pending_msg = Some((msg_type, payload_len));
                (msg_type, payload_len)
            }
        };

        while self.payload_pos < payload_len {
            match reader.read(&mut self.payload[self.payload_pos..payload_len]) {
                Ok(0) => {
                    let actual = self.payload_pos;
                    self.reset();
                    return Err(FrameIoError::Protocol(ProtocolError::TruncatedPayload {
                        expected: payload_len,
                        actual,
                    }));
                }
                Ok(n) => self.payload_pos += n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e)
                    if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut) =>
                {
                    return Ok(ReadStatus::WouldBlock);
                }
                Err(e) => {
                    self.reset();
                    return Err(FrameIoError::Io(e));
                }
            }
        }

        let frame = RelayFrame {
            msg_type,
            slot_id: self.header[2],
            dst_ipv4: [
                self.header[4],
                self.header[5],
                self.header[6],
                self.header[7],
            ],
            dst_port: u16::from_be_bytes([self.header[8], self.header[9]]),
            src_port: u16::from_be_bytes([self.header[10], self.header[11]]),
            payload: std::mem::take(&mut self.payload),
        };
        self.reset();
        Ok(ReadStatus::Frame(frame))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ChunkedWouldBlockReader {
        bytes: Vec<u8>,
        pos: usize,
        toggle: bool,
    }
    impl Read for ChunkedWouldBlockReader {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.toggle = !self.toggle;
            if self.toggle {
                return Err(io::Error::from(io::ErrorKind::WouldBlock));
            }
            if self.pos >= self.bytes.len() {
                return Ok(0);
            }
            let take = 3.min(buf.len()).min(self.bytes.len() - self.pos);
            buf[..take].copy_from_slice(&self.bytes[self.pos..self.pos + take]);
            self.pos += take;
            Ok(take)
        }
    }

    #[test]
    fn frame_reader_preserves_state_across_would_block() {
        let f = RelayFrame {
            msg_type: MsgType::UdpBroadcast,
            slot_id: 2,
            dst_ipv4: [10, 200, 1, 255],
            dst_port: 27015,
            src_port: 4982,
            payload: b"split-lan-test".to_vec(),
        };
        let encoded = f.encode().expect("encode");
        let mut r = ChunkedWouldBlockReader {
            bytes: encoded,
            pos: 0,
            toggle: false,
        };
        let mut fr = FrameReader::default();
        let got = loop {
            match fr.poll_frame(&mut r).expect("poll") {
                ReadStatus::Frame(frame) => break frame,
                ReadStatus::WouldBlock => continue,
                ReadStatus::Eof => panic!("unexpected EOF"),
            }
        };
        assert_eq!(got, f);
        assert!(matches!(fr.poll_frame(&mut r), Ok(ReadStatus::WouldBlock)));
        assert!(matches!(fr.poll_frame(&mut r), Ok(ReadStatus::Eof)));
    }

    #[test]
    fn round_trips_frame_and_validates_bounds() {
        let frame = RelayFrame {
            msg_type: MsgType::UdpBroadcast,
            slot_id: 2,
            dst_ipv4: [255, 255, 255, 255],
            dst_port: 47584,
            src_port: 47585,
            payload: b"hello-split".to_vec(),
        };
        let encoded = frame.encode().expect("encode");
        assert_eq!(encoded.len(), HEADER_LEN + 11);
        let decoded = RelayFrame::decode(&encoded).expect("decode");
        assert_eq!(decoded, frame);

        let oversized = RelayFrame {
            payload: vec![0u8; MAX_PAYLOAD_LEN + 1],
            ..frame
        };
        assert!(matches!(
            oversized.encode(),
            Err(ProtocolError::PayloadTooLarge(_))
        ));
        assert!(matches!(
            RelayFrame::decode(&encoded[..4]),
            Err(ProtocolError::TruncatedHeader(4))
        ));
        let mut bad_ver = encoded.clone();
        bad_ver[0] = 99;
        assert!(matches!(
            RelayFrame::decode(&bad_ver),
            Err(ProtocolError::UnsupportedVersion(99))
        ));

        let mut bad_flags = encoded.clone();
        bad_flags[3] = 0x01;
        assert!(matches!(
            RelayFrame::decode(&bad_flags),
            Err(ProtocolError::InvalidHeaderReserved {
                flags: 1,
                reserved: 0
            })
        ));
        assert!(matches!(
            read_frame(&mut &bad_flags[..]),
            Err(FrameIoError::Protocol(
                ProtocolError::InvalidHeaderReserved {
                    flags: 1,
                    reserved: 0
                }
            ))
        ));
        let mut fr_flags = FrameReader::default();
        assert!(matches!(
            fr_flags.poll_frame(&mut &bad_flags[..]),
            Err(FrameIoError::Protocol(
                ProtocolError::InvalidHeaderReserved {
                    flags: 1,
                    reserved: 0
                }
            ))
        ));

        let mut bad_reserved = encoded.clone();
        bad_reserved[14] = 0x12;
        assert!(matches!(
            RelayFrame::decode(&bad_reserved),
            Err(ProtocolError::InvalidHeaderReserved {
                flags: 0,
                reserved: 0x1200
            })
        ));

        let mut with_trailing = encoded.clone();
        with_trailing.extend_from_slice(&[0xaa, 0xbb]);
        assert!(matches!(
            RelayFrame::decode(&with_trailing),
            Err(ProtocolError::TrailingBytes(2))
        ));

        let truncated_payload = &encoded[..HEADER_LEN + 3];
        let mut fr_trunc = FrameReader::default();
        assert!(matches!(
            fr_trunc.poll_frame(&mut &truncated_payload[..]),
            Err(FrameIoError::Protocol(ProtocolError::TruncatedPayload {
                expected: 11,
                actual: 3
            }))
        ));
    }
}
