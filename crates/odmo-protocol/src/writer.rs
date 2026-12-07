use crate::opcode::CHECKSUM_VALIDATION;

#[derive(Debug, Clone, Default)]
pub struct PacketWriter {
    buffer: Vec<u8>,
}

impl PacketWriter {
    pub fn new(packet_type: i16) -> Self {
        let mut buffer = Vec::with_capacity(32);
        buffer.extend_from_slice(&0_u16.to_le_bytes());
        buffer.extend_from_slice(&packet_type.to_le_bytes());
        Self { buffer }
    }

    pub fn write_u8(&mut self, value: u8) {
        self.buffer.push(value);
    }

    pub fn write_i8(&mut self, value: i8) {
        self.buffer.push(value as u8);
    }

    pub fn write_i16(&mut self, value: i16) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u16(&mut self, value: u16) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_i32(&mut self, value: i32) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_i64(&mut self, value: i64) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u64(&mut self, value: u64) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_u32(&mut self, value: u32) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_f32(&mut self, value: f32) {
        self.buffer.extend_from_slice(&value.to_le_bytes());
    }

    pub fn write_bytes(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
    }

    pub fn write_u32_at(&mut self, value: u32, pos: usize) {
        self.buffer[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn write_i32_at(&mut self, value: i32, pos: usize) {
        self.buffer[pos..pos + 4].copy_from_slice(&value.to_le_bytes());
    }

    pub fn write_string(&mut self, value: &str) {
        let max_len = usize::from(u8::MAX);
        let len = if value.len() <= max_len {
            value.len()
        } else {
            value.floor_char_boundary(max_len)
        };
        self.write_u8(len as u8);
        self.buffer.extend_from_slice(&value.as_bytes()[..len]);
        self.write_u8(0);
    }

    pub fn write_fixed_wide_string(&mut self, value: &str, char_count: usize) {
        let mut wide: Vec<u16> = value.encode_utf16().take(char_count).collect();
        wide.resize(char_count, 0);
        for code_unit in wide {
            self.write_u16(code_unit);
        }
    }

    /// Write a modern variable-length string: `[u16 byte-length][UTF-8 bytes]`, no
    /// terminator. The byte length is capped at 512 on a valid UTF-8 character boundary
    /// to match the client's read bound without splitting multi-byte codepoints.
    pub fn write_modern_utf8_string(&mut self, value: &str) {
        let len = if value.len() <= 512 {
            value.len()
        } else {
            value.floor_char_boundary(512)
        };
        self.write_u16(len as u16);
        self.buffer.extend_from_slice(&value.as_bytes()[..len]);
    }

    /// Write a length-prefixed UTF-16LE string: `[u8 code-unit count][units...][u16 0]`.
    /// This is the wide analogue of `write_string`, used for variable-length names.
    pub fn write_wide_string(&mut self, value: &str) {
        let mut units: Vec<u16> = value.encode_utf16().take(usize::from(u8::MAX)).collect();
        if let Some(&last) = units.last()
            && (0xD800..=0xDBFF).contains(&last)
        {
            units.pop();
        }
        self.write_u8(units.len() as u8);
        for unit in units {
            self.write_u16(unit);
        }
        self.write_u16(0);
    }

    pub fn write_string_at(&mut self, value: &str, pos: usize) {
        let max_len = usize::from(u8::MAX);
        let len = if value.len() <= max_len {
            value.len()
        } else {
            value.floor_char_boundary(max_len)
        };
        self.buffer[pos] = len as u8;
        self.buffer[pos + 1..pos + 1 + len].copy_from_slice(&value.as_bytes()[..len]);
        self.buffer[pos + 1 + len] = 0;
    }

    pub fn write_zeroes(&mut self, count: usize) {
        self.buffer.resize(self.buffer.len() + count, 0);
    }

    pub fn finalize(mut self) -> Vec<u8> {
        self.write_i16(0);
        let length = u16::try_from(self.buffer.len()).unwrap_or(u16::MAX);
        self.buffer[0..2].copy_from_slice(&length.to_le_bytes());
        let checksum = (length as i16) ^ CHECKSUM_VALIDATION;
        let checksum_idx = self.buffer.len().saturating_sub(2);
        self.buffer[checksum_idx..].copy_from_slice(&checksum.to_le_bytes());
        self.buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_string_helpers_cap_length_prefix_without_u8_or_u16_wrap() {
        let huge = "A".repeat(600);

        let mut w_str = PacketWriter::new(100);
        w_str.write_string(&huge);
        let frame = w_str.finalize();
        // Header (4) + len (1) + 255 bytes + NUL (1) + checksum (2) = 263
        assert_eq!(frame[4], u8::MAX);
        assert_eq!(frame.len(), 4 + 1 + 255 + 1 + 2);
        assert_eq!(frame[4 + 1 + 255], 0);

        let mut w_wide = PacketWriter::new(101);
        w_wide.write_wide_string(&huge);
        let wide_frame = w_wide.finalize();
        // Header (4) + len (1) + 255*2 bytes + NUL (2) + checksum (2) = 519
        assert_eq!(wide_frame[4], u8::MAX);
        assert_eq!(wide_frame.len(), 4 + 1 + 255 * 2 + 2 + 2);

        let mut w_mod = PacketWriter::new(102);
        w_mod.write_modern_utf8_string(&huge);
        let mod_frame = w_mod.finalize();
        let mod_len = u16::from_le_bytes([mod_frame[4], mod_frame[5]]);
        assert_eq!(mod_len, 512);
        assert_eq!(mod_frame.len(), 4 + 2 + 512 + 2);

        let mut w_at = PacketWriter::new(103);
        w_at.write_zeroes(257);
        w_at.write_string_at(&huge, 4);
        let at_frame = w_at.finalize();
        assert_eq!(at_frame[4], u8::MAX);
        assert_eq!(at_frame[4 + 1 + 255], 0);
    }

    #[test]
    fn finalize_saturates_oversized_length_and_reader_rejects_bad_checksums() {
        // 1. Valid 16-bit frame round-trips through PacketReader::from_frame.
        let mut w_ok = PacketWriter::new(1001);
        w_ok.write_u32(0x1234_5678);
        let ok_frame = w_ok.finalize();
        let parsed = crate::PacketReader::from_frame(&ok_frame).expect("valid 16-bit frame");
        assert_eq!(parsed.packet_type, 1001);
        assert_eq!(parsed.payload, 0x1234_5678u32.to_le_bytes());

        // 2. Corrupted 16-bit checksum is rejected with InvalidChecksum.
        let mut bad16 = ok_frame.clone();
        let last = bad16.len() - 1;
        bad16[last] ^= 0xFF;
        assert!(matches!(
            crate::PacketReader::from_frame(&bad16),
            Err(crate::ProtocolError::InvalidChecksum { .. })
        ));

        // 3. Corrupted 32-bit checksum is rejected cleanly.
        let mut bad32 = [0u8; 16];
        bad32[0..4].copy_from_slice(&16u32.to_le_bytes());
        bad32[4..6].copy_from_slice(&(-2i16).to_le_bytes());
        bad32[12..16].copy_from_slice(&(16u32 ^ 0xDEAD_BEEF).to_le_bytes());
        assert!(crate::PacketReader::from_frame(&bad32).is_err());

        // 4. Oversized (> u16::MAX) PacketWriter::finalize saturates length header to u16::MAX without wrapping.
        let mut w_huge = PacketWriter::new(1002);
        w_huge.write_zeroes(usize::from(u16::MAX) + 10);
        let huge_frame = w_huge.finalize();
        let header_len = u16::from_le_bytes([huge_frame[0], huge_frame[1]]);
        assert_eq!(header_len, u16::MAX);
    }

    #[test]
    fn modern_utf8_string_codec_preserves_multibyte_boundaries_and_rejects_overbound_lengths() {
        // 1. Empty string encodes as [0x00, 0x00] and decodes to "".
        let mut w_empty = PacketWriter::new(100);
        w_empty.write_modern_utf8_string("");
        let empty_frame = w_empty.finalize();
        assert_eq!(&empty_frame[4..6], &[0x00, 0x00]);
        let mut r_empty = crate::PacketReader::new(empty_frame[4..6].to_vec());
        assert_eq!(r_empty.read_modern_utf8_string().unwrap(), "");

        // 2. Exact 512-byte ASCII string round-trips intact.
        let exact = "x".repeat(512);
        let mut w_exact = PacketWriter::new(101);
        w_exact.write_modern_utf8_string(&exact);
        let exact_frame = w_exact.finalize();
        let mut r_exact = crate::PacketReader::new(exact_frame[4..exact_frame.len() - 2].to_vec());
        assert_eq!(r_exact.read_modern_utf8_string().unwrap(), exact);

        // 3. Multi-byte UTF-8 (3-byte CJK / 4-byte emoji) spanning byte 512 truncates on a valid char boundary.
        for ch in ['\u{AC00}', '\u{1F525}'] {
            let repeated: String = std::iter::repeat_n(ch, 200).collect();
            let mut w = PacketWriter::new(102);
            w.write_modern_utf8_string(&repeated);
            let frame = w.finalize();
            let payload = &frame[4..frame.len() - 2];
            let wire_len = u16::from_le_bytes([payload[0], payload[1]]) as usize;
            assert!(wire_len <= 512);
            assert!(
                std::str::from_utf8(&payload[2..2 + wire_len]).is_ok(),
                "truncated wire bytes must remain valid UTF-8"
            );
            let mut r = crate::PacketReader::new(payload.to_vec());
            let decoded = r.read_modern_utf8_string().unwrap();
            assert_eq!(decoded.len(), wire_len);
            assert!(decoded.chars().all(|c| c == ch));
        }

        // 4. Truncated wire payload and >512 length prefix fail cleanly.
        let mut r_short = crate::PacketReader::new(vec![0x0A, 0x00, b'a', b'b']);
        assert!(matches!(
            r_short.read_modern_utf8_string(),
            Err(crate::ProtocolError::UnexpectedEof)
        ));
        let mut r_over = crate::PacketReader::new(513u16.to_le_bytes().to_vec());
        assert!(matches!(
            r_over.read_modern_utf8_string(),
            Err(crate::ProtocolError::InvalidTextLength(513))
        ));
    }

    #[test]
    fn write_string_and_write_string_at_preserve_multibyte_utf8_boundaries() {
        for ch in ['\u{AC00}', '\u{1F525}'] {
            let repeated: String = std::iter::repeat_n(ch, 100).collect();

            let mut w = PacketWriter::new(104);
            w.write_string(&repeated);
            let frame = w.finalize();
            let len = usize::from(frame[4]);
            assert!(len <= usize::from(u8::MAX));
            assert_eq!(frame[4 + 1 + len], 0);
            let s = std::str::from_utf8(&frame[5..5 + len])
                .expect("write_string must not split multi-byte UTF-8");
            assert!(s.chars().all(|c| c == ch));

            let mut w_at = PacketWriter::new(105);
            w_at.write_zeroes(257);
            w_at.write_string_at(&repeated, 4);
            let at_frame = w_at.finalize();
            let at_len = usize::from(at_frame[4]);
            assert_eq!(at_len, len);
            assert_eq!(at_frame[4 + 1 + at_len], 0);
            let s_at = std::str::from_utf8(&at_frame[5..5 + at_len])
                .expect("write_string_at must not split multi-byte UTF-8");
            assert_eq!(s_at, s);
        }
    }

    #[test]
    fn write_wide_string_excludes_unpaired_trailing_high_surrogate_at_255_cap() {
        // 130 supplementary-plane emojis = 260 UTF-16 code units; taking 255 would split
        // the 128th emoji and leave a dangling high surrogate (0xD83D) at index 254.
        let emojis: String = std::iter::repeat_n('\u{1F525}', 130).collect();
        let mut w = PacketWriter::new(106);
        w.write_wide_string(&emojis);
        let frame = w.finalize();
        let unit_count = usize::from(frame[4]);
        assert_eq!(unit_count, 254);

        let mut units = Vec::with_capacity(unit_count);
        for i in 0..unit_count {
            let off = 5 + i * 2;
            units.push(u16::from_le_bytes([frame[off], frame[off + 1]]));
        }
        let decoded = String::from_utf16(&units)
            .expect("write_wide_string must emit valid UTF-16 without dangling high surrogates");
        assert_eq!(decoded.chars().count(), 127);
        assert!(decoded.chars().all(|c| c == '\u{1F525}'));
    }

    #[test]
    fn modern_utf8_string_round_trips_empty_ascii_and_multibyte_cleanly() {
        for sample in ["", "ODMO", "Digimon — Português / 日本語"] {
            let mut w = PacketWriter::new(107);
            w.write_modern_utf8_string(sample);
            let frame = w.finalize();
            let payload = &frame[4..frame.len() - 2];
            let wire_len = u16::from_le_bytes([payload[0], payload[1]]) as usize;
            assert_eq!(wire_len, sample.len());
            assert_eq!(&payload[2..2 + wire_len], sample.as_bytes());

            let mut reader = crate::PacketReader::new(payload.to_vec());
            let decoded = reader
                .read_modern_utf8_string()
                .expect("modern UTF-8 string round-trip must succeed");
            assert_eq!(decoded, sample);
        }
    }
}
