// SPDX-FileCopyrightText: 2026 SplitGames Contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Zero-dependency QR Code Model 2 encoder (byte mode, ECC level M, versions 1–10) plus the
//! `splitgames://verify` verification URI used by the GUI Trust Card (Section 6.3 / P1-11).
//!
//! The encoder implements the ISO/IEC 18004 pipeline: byte-mode bitstream with terminator and pad
//! codewords, Reed–Solomon ECC over GF(256) with generator polynomial 0x11D, block interleaving,
//! function patterns, zigzag codeword placement, all eight mask patterns scored by the four
//! penalty rules, BCH(15,5) format info and BCH(18,6) version info. The returned matrix has no
//! quiet zone; use [`QrCode::bitmap_with_quiet_zone`] for the standard 4-module border.

use crate::validate::valid_slug;

/// Quiet-zone width in modules required by the QR Code specification.
pub const QUIET_ZONE: usize = 4;

/// Maximum byte-mode payload for version 10 with ECC level M (byte-mode count is 16 bits).
pub const MAX_PAYLOAD_BYTES: usize = 213;

const ECC_FORMAT_BITS_M: u32 = 0b00;

const PENALTY_N1: u32 = 3;
const PENALTY_N2: u32 = 3;
const PENALTY_N3: u32 = 40;
const PENALTY_N4: u32 = 10;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum QrError {
    #[error("QR payload is too long: {0} bytes (maximum {MAX_PAYLOAD_BYTES})")]
    PayloadTooLong(usize),
    #[error("Invalid slug for verification URI: {0:?}")]
    InvalidSlug(String),
    #[error("Invalid SHA-256 hex digest for verification URI")]
    InvalidSha256,
}

/// Square QR module matrix (`true` = dark module), including an optional quiet zone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrBitmap {
    /// Width and height in modules, including the quiet zone.
    pub size: usize,
    /// Row-major module colors, `size * size` entries.
    pub modules: Vec<bool>,
}

impl QrBitmap {
    /// Returns `true` when the module at `(row, col)` is dark.
    pub fn is_dark(&self, row: usize, col: usize) -> bool {
        self.modules[row * self.size + col]
    }
}

/// Encoded QR Code matrix.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrCode {
    version: u8,
    size: usize,
    modules: Vec<bool>,
}

impl QrCode {
    /// Encodes `data` in byte mode with ECC level M using the smallest version (1–10) that fits.
    pub fn encode(data: &[u8]) -> Result<Self, QrError> {
        let spec = VERSIONS
            .iter()
            .find(|s| data.len() <= s.data_capacity_bytes())
            .ok_or(QrError::PayloadTooLong(data.len()))?;

        let codewords = build_codewords(spec, data);
        let matrix = build_matrix(spec, &codewords);
        Ok(Self {
            version: spec.version,
            size: spec.size,
            modules: matrix,
        })
    }

    /// Convenience wrapper around [`QrCode::encode`] for UTF-8 text payloads.
    pub fn encode_text(text: &str) -> Result<Self, QrError> {
        Self::encode(text.as_bytes())
    }

    /// Selected QR version (`1..=10`).
    pub fn version(&self) -> u8 {
        self.version
    }

    /// Module count per side, excluding the quiet zone.
    pub fn size(&self) -> usize {
        self.size
    }

    /// Returns `true` when the module at `(row, col)` is dark.
    pub fn module(&self, row: usize, col: usize) -> bool {
        self.modules[row * self.size + col]
    }

    /// Returns the raw row-major module matrix without a quiet zone.
    pub fn modules(&self) -> &[bool] {
        &self.modules
    }

    /// Returns a square matrix padded with a light border of `quiet` modules on all sides.
    pub fn bitmap_with_quiet_zone(&self, quiet: usize) -> QrBitmap {
        let side = self.size + quiet * 2;
        let mut modules = vec![false; side * side];
        for row in 0..self.size {
            for col in 0..self.size {
                modules[(row + quiet) * side + (col + quiet)] =
                    self.modules[row * self.size + col];
            }
        }
        QrBitmap { size: side, modules }
    }
}

/// Builds the no-PII `splitgames://verify` URI embedded in the Trust Card QR code.
///
/// Query parameters are emitted in a fixed order (`slug`, `v`, `tier`, `trust`, `sha256`) using
/// percent-encoding for values outside the RFC 3986 unreserved set. The slug must pass
/// [`valid_slug`] and `sha256` must be a 64-character hexadecimal digest.
pub fn verification_uri(
    slug: &str,
    version: &str,
    tier: &str,
    trust: &str,
    sha256: &str,
) -> Result<String, QrError> {
    if !valid_slug(slug) {
        return Err(QrError::InvalidSlug(slug.to_string()));
    }
    if sha256.len() != 64 || !sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(QrError::InvalidSha256);
    }
    let mut uri = String::from("splitgames://verify?slug=");
    push_query_value(&mut uri, slug);
    uri.push_str("&v=");
    push_query_value(&mut uri, version);
    uri.push_str("&tier=");
    push_query_value(&mut uri, tier);
    uri.push_str("&trust=");
    push_query_value(&mut uri, trust);
    uri.push_str("&sha256=");
    push_query_value(&mut uri, &sha256.to_ascii_lowercase());
    Ok(uri)
}

fn push_query_value(out: &mut String, value: &str) {
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push('%');
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out.push(char::from(HEX[(byte >> 4) as usize]));
            out.push(char::from(HEX[(byte & 0x0F) as usize]));
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct VersionSpec {
    version: u8,
    size: usize,
    total_codewords: usize,
    ecc_per_block: usize,
    blocks: usize,
    alignment: &'static [usize],
}

const VERSIONS: [VersionSpec; 10] = [
    VersionSpec { version: 1, size: 21, total_codewords: 26, ecc_per_block: 10, blocks: 1, alignment: &[] },
    VersionSpec { version: 2, size: 25, total_codewords: 44, ecc_per_block: 16, blocks: 1, alignment: &[6, 18] },
    VersionSpec { version: 3, size: 29, total_codewords: 70, ecc_per_block: 26, blocks: 1, alignment: &[6, 22] },
    VersionSpec { version: 4, size: 33, total_codewords: 100, ecc_per_block: 18, blocks: 2, alignment: &[6, 26] },
    VersionSpec { version: 5, size: 37, total_codewords: 134, ecc_per_block: 24, blocks: 2, alignment: &[6, 30] },
    VersionSpec { version: 6, size: 41, total_codewords: 172, ecc_per_block: 16, blocks: 4, alignment: &[6, 34] },
    VersionSpec { version: 7, size: 45, total_codewords: 196, ecc_per_block: 18, blocks: 4, alignment: &[6, 22, 38] },
    VersionSpec { version: 8, size: 49, total_codewords: 242, ecc_per_block: 22, blocks: 4, alignment: &[6, 24, 42] },
    VersionSpec { version: 9, size: 53, total_codewords: 292, ecc_per_block: 22, blocks: 5, alignment: &[6, 26, 46] },
    VersionSpec { version: 10, size: 57, total_codewords: 346, ecc_per_block: 26, blocks: 5, alignment: &[6, 28, 50] },
];

impl VersionSpec {
    fn data_codewords(&self) -> usize {
        self.total_codewords - self.ecc_per_block * self.blocks
    }

    /// Maximum byte-mode payload size for this version and ECC level.
    fn data_capacity_bytes(&self) -> usize {
        let count_bits = if self.version <= 9 { 8 } else { 16 };
        (self.data_codewords() * 8 - 4 - count_bits) / 8
    }

    /// Data codeword count per block; blocks with fewer codewords come first (ISO/IEC 18004).
    fn block_data_lengths(&self) -> Vec<usize> {
        let total = self.data_codewords();
        let base = total / self.blocks;
        let extra = total % self.blocks;
        (0..self.blocks)
            .map(|i| if i < self.blocks - extra { base } else { base + 1 })
            .collect()
    }

    fn remainder_bits(&self) -> usize {
        match self.version {
            1 => 0,
            2..=6 => 7,
            _ => 0,
        }
    }
}

fn build_codewords(spec: &VersionSpec, data: &[u8]) -> Vec<u8> {
    let capacity_bits = spec.data_codewords() * 8;
    let count_bits = if spec.version <= 9 { 8 } else { 16 };
    let mut bits: Vec<bool> = Vec::with_capacity(capacity_bits);

    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, data.len() as u32, count_bits);
    for &byte in data {
        push_bits(&mut bits, u32::from(byte), 8);
    }

    // Up to four terminator zero bits, then zero-pad to a codeword boundary.
    let terminator = (capacity_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, terminator);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }

    // Alternating pad codewords 0xEC / 0x11.
    let mut pad = 0xECu32;
    while bits.len() < capacity_bits {
        push_bits(&mut bits, pad, 8);
        pad = if pad == 0xEC { 0x11 } else { 0xEC };
    }
    debug_assert_eq!(bits.len(), capacity_bits);

    let data_codewords: Vec<u8> = bits
        .as_chunks::<8>()
        .0
        .iter()
        .map(|chunk| {
            chunk
                .iter()
                .fold(0u8, |acc, &bit| (acc << 1) | u8::from(bit))
        })
        .collect();

    let divisor = reed_solomon_divisor(spec.ecc_per_block);
    let mut blocks: Vec<(Vec<u8>, Vec<u8>)> = Vec::with_capacity(spec.blocks);
    let mut offset = 0usize;
    for length in spec.block_data_lengths() {
        let block = data_codewords[offset..offset + length].to_vec();
        offset += length;
        let ecc = reed_solomon_remainder(&block, &divisor);
        blocks.push((block, ecc));
    }
    debug_assert_eq!(offset, data_codewords.len());

    let mut out = Vec::with_capacity(spec.total_codewords);
    let max_data_len = blocks.iter().map(|(data, _)| data.len()).max().unwrap_or(0);
    for index in 0..max_data_len {
        for (data, _) in &blocks {
            if let Some(&cw) = data.get(index) {
                out.push(cw);
            }
        }
    }
    for index in 0..spec.ecc_per_block {
        for (_, ecc) in &blocks {
            out.push(ecc[index]);
        }
    }
    debug_assert_eq!(out.len(), spec.total_codewords);
    out
}

fn push_bits(bits: &mut Vec<bool>, value: u32, len: usize) {
    for shift in (0..len).rev() {
        bits.push((value >> shift) & 1 != 0);
    }
}

fn get_bit(value: u32, index: usize) -> bool {
    (value >> index) & 1 != 0
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut product = 0u8;
    for _ in 0..8 {
        if b & 1 != 0 {
            product ^= a;
        }
        let high = a & 0x80 != 0;
        a <<= 1;
        if high {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    product
}

fn reed_solomon_divisor(degree: usize) -> Vec<u8> {
    let mut result = vec![0u8; degree];
    result[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            result[j] = gf_mul(result[j], root);
            if j + 1 < degree {
                result[j] ^= result[j + 1];
            }
        }
        root = gf_mul(root, 0x02);
    }
    result
}

fn reed_solomon_remainder(data: &[u8], divisor: &[u8]) -> Vec<u8> {
    let mut result = vec![0u8; divisor.len()];
    for &byte in data {
        let factor = byte ^ result[0];
        result.copy_within(1.., 0);
        if let Some(last) = result.last_mut() {
            *last = 0;
        }
        for (rem, &coef) in result.iter_mut().zip(divisor) {
            *rem ^= gf_mul(coef, factor);
        }
    }
    result
}

struct Matrix {
    size: usize,
    modules: Vec<bool>,
    function: Vec<bool>,
}

impl Matrix {
    fn new(size: usize) -> Self {
        Self {
            size,
            modules: vec![false; size * size],
            function: vec![false; size * size],
        }
    }

    fn set_function(&mut self, row: usize, col: usize, dark: bool) {
        let idx = row * self.size + col;
        self.modules[idx] = dark;
        self.function[idx] = true;
    }

    fn draw_function_patterns(&mut self, spec: &VersionSpec) {
        let size = self.size;
        // Timing patterns (drawn first so finder/alignment patterns overwrite corners).
        for i in 0..size {
            self.set_function(i, 6, i % 2 == 0);
            self.set_function(6, i, i % 2 == 0);
        }
        // Finder patterns with separators.
        self.draw_finder(3, 3);
        self.draw_finder(size as isize - 4, 3);
        self.draw_finder(3, size as isize - 4);
        // Alignment patterns (skip the three finder corners).
        let centers = spec.alignment;
        let count = centers.len();
        for (row_idx, &cy) in centers.iter().enumerate() {
            for (col_idx, &cx) in centers.iter().enumerate() {
                let is_finder_corner = (row_idx == 0 && col_idx == 0)
                    || (row_idx == 0 && col_idx == count - 1)
                    || (row_idx == count - 1 && col_idx == 0);
                if !is_finder_corner {
                    self.draw_alignment(cx, cy);
                }
            }
        }
        // Reserve format areas (drawn again for each mask) and the fixed dark module.
        self.draw_format_bits(0);
        if spec.version >= 7 {
            self.draw_version_info(spec.version);
        }
    }

    fn draw_finder(&mut self, center_x: isize, center_y: isize) {
        for dy in -4isize..=4 {
            for dx in -4isize..=4 {
                let x = center_x + dx;
                let y = center_y + dy;
                if x >= 0 && y >= 0 && (x as usize) < self.size && (y as usize) < self.size {
                    let distance = dx.abs().max(dy.abs());
                    self.set_function(y as usize, x as usize, distance != 2 && distance != 4);
                }
            }
        }
    }

    fn draw_alignment(&mut self, center_x: usize, center_y: usize) {
        for dy in -2isize..=2 {
            for dx in -2isize..=2 {
                let x = (center_x as isize + dx) as usize;
                let y = (center_y as isize + dy) as usize;
                self.set_function(y, x, dx.abs().max(dy.abs()) != 1);
            }
        }
    }

    fn draw_format_bits(&mut self, mask: u8) {
        let data = (ECC_FORMAT_BITS_M << 3) | u32::from(mask);
        let mut rem = data;
        for _ in 0..10 {
            rem = (rem << 1) ^ ((rem >> 9) * 0x537);
        }
        let bits = ((data << 10) | rem) ^ 0x5412;
        let size = self.size;

        // First copy around the top-left finder.
        for i in 0..=5 {
            self.set_function(i, 8, get_bit(bits, i));
        }
        self.set_function(7, 8, get_bit(bits, 6));
        self.set_function(8, 8, get_bit(bits, 7));
        self.set_function(8, 7, get_bit(bits, 8));
        for i in 9..15 {
            self.set_function(8, 14 - i, get_bit(bits, i));
        }

        // Second copy split between the top-right and bottom-left finders.
        for i in 0..8 {
            self.set_function(8, size - 1 - i, get_bit(bits, i));
        }
        for i in 8..15 {
            self.set_function(size - 15 + i, 8, get_bit(bits, i));
        }
        self.set_function(size - 8, 8, true);
    }

    fn draw_version_info(&mut self, version: u8) {
        let mut rem = u32::from(version);
        for _ in 0..12 {
            rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
        }
        let bits = (u32::from(version) << 12) | rem;
        for i in 0..18 {
            let bit = get_bit(bits, i);
            let a = self.size - 11 + i % 3;
            let b = i / 3;
            self.set_function(b, a, bit);
            self.set_function(a, b, bit);
        }
    }

    fn draw_codewords(&mut self, spec: &VersionSpec, codewords: &[u8]) {
        let size = self.size as isize;
        let total_bits = codewords.len() * 8;
        let data_modules = self.function.iter().filter(|&&is_fn| !is_fn).count();
        debug_assert_eq!(data_modules, total_bits + spec.remainder_bits());
        let mut bit_index = 0usize;
        let mut right = size - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..size {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let upward = ((right + 1) & 2) == 0;
                    let y = if upward { size - 1 - vert } else { vert } as usize;
                    let idx = y * self.size + x;
                    if !self.function[idx] && bit_index < total_bits {
                        let byte = codewords[bit_index >> 3];
                        let dark = (byte >> (7 - (bit_index & 7))) & 1 != 0;
                        self.modules[idx] = dark;
                        bit_index += 1;
                    }
                }
            }
            right -= 2;
        }
        debug_assert_eq!(bit_index, total_bits);
        // Any leftover non-function modules are remainder bits and stay light.
    }
}

fn build_matrix(spec: &VersionSpec, codewords: &[u8]) -> Vec<bool> {
    let mut matrix = Matrix::new(spec.size);
    matrix.draw_function_patterns(spec);
    matrix.draw_codewords(spec, codewords);

    let mut best_score = u32::MAX;
    let mut best_mask = 0u8;
    let mut best_modules: Vec<bool> = Vec::new();
    for mask in 0..8u8 {
        let mut trial = matrix.modules.clone();
        // Format bits are function modules; redraw them for the candidate mask before masking.
        {
            let mut format = Matrix {
                size: spec.size,
                modules: trial,
                function: matrix.function.clone(),
            };
            format.draw_format_bits(mask);
            trial = format.modules;
        }
        apply_mask(&mut trial, &matrix.function, spec.size, mask);
        let score = penalty_score(&trial, spec.size);
        if score < best_score {
            best_score = score;
            best_mask = mask;
            best_modules = trial;
        }
    }
    debug_assert!(best_mask < 8);
    best_modules
}

fn apply_mask(modules: &mut [bool], function: &[bool], size: usize, mask: u8) {
    for y in 0..size {
        for x in 0..size {
            let idx = y * size + x;
            if function[idx] {
                continue;
            }
            let invert = match mask {
                0 => (x + y) % 2 == 0,
                1 => y % 2 == 0,
                2 => x % 3 == 0,
                3 => (x + y) % 3 == 0,
                4 => (x / 3 + y / 2) % 2 == 0,
                5 => (x * y) % 2 + (x * y) % 3 == 0,
                6 => ((x * y) % 2 + (x * y) % 3) % 2 == 0,
                7 => ((x + y) % 2 + (x * y) % 3) % 2 == 0,
                _ => false,
            };
            if invert {
                modules[idx] = !modules[idx];
            }
        }
    }
}

fn penalty_score(modules: &[bool], size: usize) -> u32 {
    let mut result = 0u32;
    let mut column = vec![false; size];

    for y in 0..size {
        result += line_penalty(&modules[y * size..(y + 1) * size]);
    }
    for x in 0..size {
        for (y, slot) in column.iter_mut().enumerate() {
            *slot = modules[y * size + x];
        }
        result += line_penalty(&column);
    }

    for y in 0..size - 1 {
        for x in 0..size - 1 {
            let color = modules[y * size + x];
            if color == modules[y * size + x + 1]
                && color == modules[(y + 1) * size + x]
                && color == modules[(y + 1) * size + x + 1]
            {
                result += PENALTY_N2;
            }
        }
    }

    let dark = modules.iter().filter(|&&m| m).count() as i64;
    let total = (size * size) as i64;
    let deviation = (dark * 20 - total * 10).abs();
    let k = ((deviation + total - 1) / total - 1).max(0);
    result += (k as u32) * PENALTY_N4;
    result
}

fn line_penalty(line: &[bool]) -> u32 {
    let size = line.len() as i32;
    let mut result = 0u32;
    let mut run_color = false;
    let mut run_length = 0i32;
    let mut history = [0i32; 7];

    for &color in line {
        if color == run_color {
            run_length += 1;
            if run_length == 5 {
                result += PENALTY_N1;
            } else if run_length > 5 {
                result += 1;
            }
        } else {
            finder_penalty_add_history(run_length, &mut history, size);
            if !run_color {
                result += finder_penalty_count_patterns(&history) * PENALTY_N3;
            }
            run_color = color;
            run_length = 1;
        }
    }
    result +=
        finder_penalty_terminate_and_count(run_color, run_length, &mut history, size) * PENALTY_N3;
    result
}

fn finder_penalty_add_history(
    current_run_length: i32,
    run_history: &mut [i32; 7],
    size: i32,
) {
    let mut length = current_run_length;
    if run_history[0] == 0 {
        length += size;
    }
    run_history.copy_within(0..6, 1);
    run_history[0] = length;
}

fn finder_penalty_count_patterns(run_history: &[i32; 7]) -> u32 {
    let n = run_history[1];
    let core = n > 0
        && run_history[2] == n
        && run_history[3] == n * 3
        && run_history[4] == n
        && run_history[5] == n;
    let mut count = 0;
    if core && run_history[0] >= n * 4 && run_history[6] >= n {
        count += 1;
    }
    if core && run_history[6] >= n * 4 && run_history[0] >= n {
        count += 1;
    }
    count
}

fn finder_penalty_terminate_and_count(
    run_color: bool,
    mut run_length: i32,
    run_history: &mut [i32; 7],
    size: i32,
) -> u32 {
    if run_color {
        finder_penalty_add_history(run_length, run_history, size);
        run_length = 0;
    }
    run_length += size;
    finder_penalty_add_history(run_length, run_history, size);
    finder_penalty_count_patterns(run_history)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capacity_boundaries_select_versions_1_through_10() {
        let cases = [
            (0usize, 1u8),
            (14, 1),
            (15, 2),
            (26, 2),
            (27, 3),
            (42, 3),
            (43, 4),
            (62, 4),
            (63, 5),
            (84, 5),
            (85, 6),
            (106, 6),
            (107, 7),
            (122, 7),
            (123, 8),
            (152, 8),
            (153, 9),
            (180, 9),
            (181, 10),
            (MAX_PAYLOAD_BYTES, 10),
        ];
        for (len, expected_version) in cases {
            let payload = vec![b'a'; len];
            let qr = QrCode::encode(&payload).expect("payload fits");
            assert_eq!(
                qr.version(),
                expected_version,
                "payload length {len}"
            );
            assert_eq!(qr.size(), 17 + 4 * usize::from(expected_version));
            assert_eq!(qr.modules().len(), qr.size() * qr.size());
        }
        let too_long = vec![b'a'; MAX_PAYLOAD_BYTES + 1];
        assert_eq!(
            QrCode::encode(&too_long),
            Err(QrError::PayloadTooLong(MAX_PAYLOAD_BYTES + 1))
        );
    }

    #[test]
    fn finder_and_timing_patterns_are_placed_correctly() {
        let qr = QrCode::encode_text("hi").expect("encode");
        assert_eq!(qr.version(), 1);
        assert_eq!(qr.size(), 21);
        // Finder pattern top-left 7x7 ring + 3x3 center, with light separator.
        for row in 0..7usize {
            for col in 0..7usize {
                let dark = matches!(row, 0 | 6)
                    || matches!(col, 0 | 6)
                    || ((2..=4).contains(&row) && (2..=4).contains(&col));
                assert_eq!(qr.module(row, col), dark, "finder ({row},{col})");
            }
        }
        for i in 0..8usize {
            assert!(!qr.module(7, i));
            assert!(!qr.module(i, 7));
        }
        // Finder patterns in the other two corners.
        assert!(qr.module(0, 20));
        assert!(qr.module(20, 0));
        // Timing pattern alternates starting dark at even coordinates.
        for i in 8..13usize {
            assert_eq!(qr.module(6, i), i % 2 == 0);
            assert_eq!(qr.module(i, 6), i % 2 == 0);
        }
        // Dark module at (4*version + 9, 8).
        assert!(qr.module(13, 8));
    }

    #[test]
    fn quiet_zone_bitmap_adds_four_light_modules_on_every_side() {
        let qr = QrCode::encode_text("hi").expect("encode");
        let bitmap = qr.bitmap_with_quiet_zone(QUIET_ZONE);
        assert_eq!(bitmap.size, qr.size() + QUIET_ZONE * 2);
        assert_eq!(bitmap.modules.len(), bitmap.size * bitmap.size);
        for i in 0..bitmap.size {
            for j in 0..bitmap.size {
                let in_border = i < QUIET_ZONE
                    || j < QUIET_ZONE
                    || i >= bitmap.size - QUIET_ZONE
                    || j >= bitmap.size - QUIET_ZONE;
                if in_border {
                    assert!(!bitmap.is_dark(i, j), "border ({i},{j}) must be light");
                } else {
                    assert_eq!(
                        bitmap.is_dark(i, j),
                        qr.module(i - QUIET_ZONE, j - QUIET_ZONE)
                    );
                }
            }
        }
    }

    #[test]
    fn known_answer_matrix_matches_qrencode_reference_for_version_1() {
        // Reference matrix produced by `qrencode -t ASCII -l M -m 0 -8 "hi"` (byte mode).
        let expected: [&str; 21] = [
            "111111100111101111111",
            "100000100110101000001",
            "101110101101101011101",
            "101110101100101011101",
            "101110101001101011101",
            "100000101100101000001",
            "111111101010101111111",
            "000000001011100000000",
            "101111100000101111100",
            "011101010010100100001",
            "001100110101010011110",
            "111010000100000110100",
            "111010100001010010101",
            "000000001001111001001",
            "111111100010101100010",
            "100000101111111001001",
            "101110101000100100100",
            "101110101110100100100",
            "101110101001010011100",
            "100000100110000110100",
            "111111101011010011110",
        ];
        let qr = QrCode::encode_text("hi").expect("encode");
        let actual: Vec<String> = (0..qr.size())
            .map(|row| {
                (0..qr.size())
                    .map(|col| if qr.module(row, col) { '1' } else { '0' })
                    .collect()
            })
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn verification_uri_matrix_is_stable_across_versions() {
        let sha = "a".repeat(64);
        let uri = verification_uri("cod-bo2-mp", "1.2.3", "tier2", "unsigned", &sha)
            .expect("uri");
        let qr = QrCode::encode_text(&uri).expect("uri encodes");
        assert_eq!(qr.version(), 8);
        assert_eq!(qr.size(), 49);
        // Matrix digest for regression detection (verified externally with zbarimg).
        let text: String = (0..qr.size())
            .flat_map(|row| {
                let line: String = (0..qr.size())
                    .map(|col| if qr.module(row, col) { '1' } else { '0' })
                    .collect();
                [line, "\n".to_string()]
            })
            .collect();
        assert_eq!(
            crate::sha256::sha256_hex(text.as_bytes()),
            "62ca0a4ab704053450d346957b15089c22f94e6f7c2b6fefc99049c90bec973d"
        );
    }

    #[test]
    fn verification_uri_is_stable_encoded_and_encodable() {
        let sha = "a".repeat(64);
        let uri = verification_uri(
            "cod-bo2-mp",
            "1.2.3+build",
            "tier2",
            "unsigned",
            &sha,
        )
        .expect("uri");
        assert_eq!(
            uri,
            format!(
                "splitgames://verify?slug=cod-bo2-mp&v=1.2.3%2Bbuild&tier=tier2&trust=unsigned&sha256={sha}"
            )
        );
        // Shorter than MAX_PAYLOAD_BYTES: the Trust Card QR fits in version 8 or less.
        let qr = QrCode::encode_text(&uri).expect("uri encodes");
        assert!(qr.version() <= 8);
        assert!(qr.version() >= 7);

        assert_eq!(
            verification_uri("../bad", "1.0.0", "tier0", "unsigned", &sha),
            Err(QrError::InvalidSlug("../bad".to_string()))
        );
        assert_eq!(
            verification_uri("ok", "1.0.0", "tier0", "unsigned", "abcd"),
            Err(QrError::InvalidSha256)
        );
        assert_eq!(
            verification_uri("ok", "1.0.0", "tier0", "unsigned", &"g".repeat(64)),
            Err(QrError::InvalidSha256)
        );
        // Uppercase hex is normalized to lowercase in the URI.
        let upper = verification_uri("ok", "1.0.0", "tier0", "unsigned", &"A".repeat(64))
            .expect("uri");
        assert!(upper.ends_with(&"a".repeat(64)));
    }
}
