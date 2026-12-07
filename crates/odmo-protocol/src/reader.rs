use std::io::{Cursor, Read, Seek, SeekFrom};

use crate::{error::ProtocolError, opcode::CHECKSUM_VALIDATION};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawPacket {
    pub length: u16,
    pub packet_type: i16,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct PacketReader {
    cursor: Cursor<Vec<u8>>,
}

impl PacketReader {
    pub fn from_frame(frame: &[u8]) -> Result<RawPacket, ProtocolError> {
        if frame.len() < 6 {
            return Err(ProtocolError::PacketTooShort);
        }

        // Check for 32-bit framed header (u32 LE length, u32 LE checksum with 0x2B4D1A3C).
        if frame.len() >= 10 {
            let n = frame.len();
            let u32_len = u32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]) as usize;
            if u32_len == n {
                let checksum =
                    u32::from_le_bytes([frame[n - 4], frame[n - 3], frame[n - 2], frame[n - 1]]);
                let expected = (u32_len as u32) ^ 0x2B4D1A3C_u32;
                if checksum == expected {
                    let packet_type = i16::from_le_bytes([frame[4], frame[5]]);
                    let payload = frame[6..n - 4].to_vec();
                    return Ok(RawPacket {
                        length: u16::try_from(n).unwrap_or(u16::MAX),
                        packet_type,
                        payload,
                    });
                }
            }
        }

        let mut reader = Self::new(frame.to_vec());
        let length = reader.read_u16()?;

        if usize::from(length) != frame.len() {
            return Err(ProtocolError::PacketTooShort);
        }

        let packet_type = reader.read_i16()?;

        reader.seek(u64::from(length.saturating_sub(2)))?;
        let checksum = reader.read_i16()?;
        let expected = (length as i16) ^ CHECKSUM_VALIDATION;
        if checksum != expected {
            return Err(ProtocolError::InvalidChecksum {
                length: usize::from(length),
                expected,
                actual: checksum,
            });
        }

        reader.seek(4)?;
        let payload_len = usize::from(length).saturating_sub(6);
        let payload = reader.read_bytes(payload_len)?;

        Ok(RawPacket {
            length,
            packet_type,
            payload,
        })
    }

    pub fn new(buffer: Vec<u8>) -> Self {
        Self {
            cursor: Cursor::new(buffer),
        }
    }

    pub fn seek(&mut self, position: u64) -> Result<(), ProtocolError> {
        self.cursor
            .seek(SeekFrom::Start(position))
            .map(|_| ())
            .map_err(|_| ProtocolError::UnexpectedEof)
    }

    pub fn position(&self) -> u64 {
        self.cursor.position()
    }

    pub fn read_u8(&mut self) -> Result<u8, ProtocolError> {
        let mut buf = [0_u8; 1];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(buf[0])
    }

    pub fn read_i16(&mut self) -> Result<i16, ProtocolError> {
        let mut buf = [0_u8; 2];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(i16::from_le_bytes(buf))
    }

    pub fn read_u16(&mut self) -> Result<u16, ProtocolError> {
        let mut buf = [0_u8; 2];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(u16::from_le_bytes(buf))
    }

    pub fn read_u32(&mut self) -> Result<u32, ProtocolError> {
        let mut buf = [0_u8; 4];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(u32::from_le_bytes(buf))
    }

    pub fn read_u64(&mut self) -> Result<u64, ProtocolError> {
        let mut buf = [0_u8; 8];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(u64::from_le_bytes(buf))
    }

    pub fn read_i32(&mut self) -> Result<i32, ProtocolError> {
        let mut buf = [0_u8; 4];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(i32::from_le_bytes(buf))
    }

    pub fn read_f32(&mut self) -> Result<f32, ProtocolError> {
        let mut buf = [0_u8; 4];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(f32::from_le_bytes(buf))
    }

    pub fn read_bytes(&mut self, len: usize) -> Result<Vec<u8>, ProtocolError> {
        if len > self.remaining_len() {
            return Err(ProtocolError::UnexpectedEof);
        }
        let mut buf = vec![0_u8; len];
        self.cursor
            .read_exact(&mut buf)
            .map_err(|_| ProtocolError::UnexpectedEof)?;
        Ok(buf)
    }

    pub fn remaining_len(&self) -> usize {
        usize::try_from(self.cursor.position())
            .map_or(0, |pos| self.cursor.get_ref().len().saturating_sub(pos))
    }

    pub fn read_string(&mut self) -> Result<String, ProtocolError> {
        let len = self.read_u8()? as usize;
        let bytes = self.read_bytes(len)?;
        let _terminator = self.read_u8()?;
        Ok(String::from_utf8_lossy(&bytes).trim().to_string())
    }

    /// Read a variable-length text field: `[u16 byte-length][UTF-8 bytes]` with no
    /// terminator, bounded at 512 bytes. A zero length yields an empty value; an
    /// over-bound length is a protocol error rather than a truncation, so a
    /// misframed stream cannot be silently absorbed.
    pub fn read_modern_utf8_string(&mut self) -> Result<String, ProtocolError> {
        let len = self.read_u16()? as usize;
        if len > 512 {
            return Err(ProtocolError::InvalidTextLength(len));
        }
        if len == 0 {
            return Ok(String::new());
        }
        let bytes = self.read_bytes(len)?;
        match String::from_utf8(bytes.clone()) {
            Ok(value) => Ok(value.trim().to_string()),
            Err(_) => Ok(String::from_utf8_lossy(&bytes).trim().to_string()),
        }
    }

    /// Read a length-prefixed UTF-16LE string: `[u8 code-unit count][units...][u16 0]`.
    /// The wide analogue of `read_string`; the count is in UTF-16 code units.
    pub fn read_wide_string(&mut self) -> Result<String, ProtocolError> {
        let len = self.read_u8()? as usize;
        if len.saturating_mul(2).saturating_add(2) > self.remaining_len() {
            return Err(ProtocolError::UnexpectedEof);
        }
        let mut units = Vec::with_capacity(len);
        for _ in 0..len {
            units.push(self.read_u16()?);
        }
        let _terminator = self.read_u16()?;
        Ok(String::from_utf16_lossy(&units).trim().to_string())
    }

    pub fn read_zstring(&mut self) -> Result<String, ProtocolError> {
        let mut out = Vec::new();
        loop {
            let byte = self.read_u8()?;
            if byte == 0 {
                break;
            }
            out.push(byte);
        }
        Ok(String::from_utf8_lossy(&out).to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reader_rejects_truncated_oversized_odd_utf16_and_near_eof_inputs_without_panicking() {
        // 1. Truncated frames (<6 bytes) and length-mismatch frames.
        for short in [&[][..], &[0, 0, 0][..], &[5, 0, 1, 0, 0][..]] {
            assert!(matches!(
                PacketReader::from_frame(short),
                Err(ProtocolError::PacketTooShort)
            ));
        }

        // 2. Oversized u8::MAX length prefix in read_string and read_wide_string on short buffer.
        let mut r_str = PacketReader::new(vec![u8::MAX, b'A', b'B']);
        assert!(matches!(
            r_str.read_string(),
            Err(ProtocolError::UnexpectedEof)
        ));

        let mut r_wide = PacketReader::new(vec![u8::MAX, 0x41, 0x00]);
        assert!(matches!(
            r_wide.read_wide_string(),
            Err(ProtocolError::UnexpectedEof)
        ));

        // 3. Odd-byte UTF-16LE tail in read_wide_string (declares 2 code units = 4B + 2B NUL, only 3B present).
        let mut r_odd = PacketReader::new(vec![2, 0x41, 0x00, 0x42]);
        assert!(matches!(
            r_odd.read_wide_string(),
            Err(ProtocolError::UnexpectedEof)
        ));

        // 4. Oversized u16::MAX and 513 lengths in read_modern_utf8_string.
        for bad_len in [513u16, u16::MAX] {
            let mut r_mod = PacketReader::new(bad_len.to_le_bytes().to_vec());
            assert!(matches!(
                r_mod.read_modern_utf8_string(),
                Err(ProtocolError::InvalidTextLength(n)) if n == usize::from(bad_len)
            ));
        }

        // 5. Near-end-of-buffer reads, unterminated zstring, and seek(u64::MAX).
        let mut r_eof = PacketReader::new(vec![1, 2, 3]);
        assert!(matches!(
            r_eof.read_u32(),
            Err(ProtocolError::UnexpectedEof)
        ));
        assert!(matches!(
            r_eof.read_bytes(4),
            Err(ProtocolError::UnexpectedEof)
        ));
        assert!(matches!(
            r_eof.read_zstring(),
            Err(ProtocolError::UnexpectedEof)
        ));
        r_eof.seek(u64::MAX).unwrap();
        assert_eq!(r_eof.remaining_len(), 0);
        assert!(matches!(
            r_eof.read_u8(),
            Err(ProtocolError::UnexpectedEof)
        ));
    }

    #[test]
    fn single_bit_flip_in_length_or_checksum_is_always_rejected_for_32bit_and_16bit_frames() {
        // 1. Valid modern 32-bit frame (22-byte server greeting, opcode -1).
        let mut modern = [0u8; 22];
        modern[0..4].copy_from_slice(&22u32.to_le_bytes());
        modern[4..6].copy_from_slice(&(-1i16).to_le_bytes());
        modern[18..22].copy_from_slice(&(22u32 ^ 0x2B4D1A3C).to_le_bytes());
        assert_eq!(PacketReader::from_frame(&modern).unwrap().packet_type, -1);

        // Flip every single bit in length (bytes 0..4) and trailing checksum (bytes 18..22).
        for byte_idx in [0usize, 1, 2, 3, 18, 19, 20, 21] {
            for bit in 0..8u8 {
                let mut mutated = modern;
                mutated[byte_idx] ^= 1u8 << bit;
                assert!(
                    PacketReader::from_frame(&mutated).is_err(),
                    "32-bit frame accepted mutated byte {byte_idx} bit {bit}"
                );
            }
        }

        // 2. Valid legacy 16-bit frame built with PacketWriter.
        let mut writer = crate::PacketWriter::new(1001);
        writer.write_u32(0xCAFE_BABE);
        let legacy = writer.finalize();
        let n = legacy.len();
        assert_eq!(PacketReader::from_frame(&legacy).unwrap().packet_type, 1001);

        // Flip every single bit in length (bytes 0..2) and trailing checksum (bytes n-2..n).
        for byte_idx in [0usize, 1, n - 2, n - 1] {
            for bit in 0..8u8 {
                let mut mutated = legacy.clone();
                mutated[byte_idx] ^= 1u8 << bit;
                assert!(
                    PacketReader::from_frame(&mutated).is_err(),
                    "16-bit frame accepted mutated byte {byte_idx} bit {bit}"
                );
            }
        }
    }

    #[test]
    fn handshake_greeting_and_client_reply_enforce_exact_wire_boundaries_and_checksums() {
        // 1. Exact 22-byte modern server greeting (Opcode -1, 12B zero payload, Checksum = 22 ^ 0x2B4D1A3C).
        let mut greeting = [0u8; 22];
        greeting[0..4].copy_from_slice(&22u32.to_le_bytes());
        greeting[4..6].copy_from_slice(&(-1i16).to_le_bytes());
        greeting[18..22].copy_from_slice(&(22u32 ^ 0x2B4D1A3C).to_le_bytes());
        let parsed_greeting = PacketReader::from_frame(&greeting).expect("valid 22B greeting");
        assert_eq!(parsed_greeting.packet_type, -1);
        assert_eq!(parsed_greeting.payload.len(), 12);

        // 2. Valid 16-byte and 30-byte modern client handshake replies (Opcode -2).
        for total_len in [16usize, 30usize] {
            let mut reply = vec![0u8; total_len];
            reply[0..4].copy_from_slice(&(total_len as u32).to_le_bytes());
            reply[4..6].copy_from_slice(&(-2i16).to_le_bytes());
            reply[total_len - 4..total_len]
                .copy_from_slice(&((total_len as u32) ^ 0x2B4D1A3C).to_le_bytes());
            let parsed = PacketReader::from_frame(&reply).expect("valid handshake reply");
            assert_eq!(parsed.packet_type, -2);
            assert_eq!(parsed.payload.len(), total_len - 10);
        }

        // 3. Truncated and bad-checksum handshake frames are strictly rejected.
        for bad_len in [0usize, 5, 9, 15, 21] {
            assert!(PacketReader::from_frame(&greeting[..bad_len]).is_err());
        }
        let mut bad_csum = greeting;
        bad_csum[21] ^= 0x01;
        assert!(PacketReader::from_frame(&bad_csum).is_err());
    }

    #[test]
    fn item_record_69_byte_wire_layout_alignment_and_truncation_invariants() {
        // Build an exact 69-byte (0x45) item wire record with boundary values at every field offset:
        // +0x00 item_id (u32), +0x04 amount (u16), +0x06 rate (u8), +0x07 level (u8),
        // +0x08 limited (u8), +0x09..+0x40 sockets/attrs (56B), +0x41 end_time (u32).
        let mut record = [0u8; 69];
        record[0x00..0x04].copy_from_slice(&90_101u32.to_le_bytes());
        record[0x04..0x06].copy_from_slice(&u16::MAX.to_le_bytes());
        record[0x06] = 100;
        record[0x07] = 15;
        record[0x08] = 1;
        record[0x09..0x41].fill(0xA5);
        record[0x41..0x45].copy_from_slice(&1_800_000_000u32.to_le_bytes());

        let mut reader = PacketReader::new(record.to_vec());
        assert_eq!(reader.read_u32().unwrap(), 90_101);
        assert_eq!(reader.read_u16().unwrap(), u16::MAX);
        assert_eq!(reader.read_u8().unwrap(), 100);
        assert_eq!(reader.read_u8().unwrap(), 15);
        assert_eq!(reader.read_u8().unwrap(), 1);
        let attrs = reader.read_bytes(56).unwrap();
        assert_eq!(attrs.len(), 56);
        assert!(attrs.iter().all(|&b| b == 0xA5));
        assert_eq!(reader.read_u32().unwrap(), 1_800_000_000);
        assert_eq!(reader.remaining_len(), 0);

        // Truncated (<69B) item records must fail cleanly with UnexpectedEof.
        for short_len in [0usize, 4, 8, 64, 68] {
            let mut short_reader = PacketReader::new(record[..short_len].to_vec());
            assert!(matches!(
                short_reader.read_bytes(69),
                Err(ProtocolError::UnexpectedEof)
            ));
        }
    }
}
