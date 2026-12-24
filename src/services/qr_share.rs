//! AirDrop-style Local QR File Share service for Neux.
//!
//! Provides:
//! 1. A pure-Rust ISO/IEC 18004 QR code encoder (Byte Mode, Versions 1..=6, ECC Level L & M,
//!    GF(256) Reed-Solomon, 8-mask penalty evaluation, BCH(15,5) format info, zero external crates).
//! 2. `LocalShareServer`: a lightweight ephemeral LAN HTTP file share server that serves a single
//!    file over `GET /<token>/<url_encoded_filename>` with automatic 5-minute expiration.

use std::collections::hash_map::RandomState;
use std::hash::{BuildHasher, Hasher};
use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::oneshot;

/// Default share session lifetime (5 minutes).
pub const DEFAULT_SHARE_TTL: Duration = Duration::from_secs(5 * 60);

/// Maximum QR version supported by the built-in encoder.
const MAX_QR_VERSION: usize = 6;

/// Error correction level for ISO/IEC 18004 QR encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EccLevel {
    /// ~7% recovery capacity.
    L,
    /// ~15% recovery capacity.
    M,
}

impl EccLevel {
    /// 2-bit format info indicator per ISO/IEC 18004 Table 12.
    fn format_bits(self) -> u16 {
        match self {
            EccLevel::L => 0b01,
            EccLevel::M => 0b00,
        }
    }
}

/// Rendered QR code module matrix (row-major, `size * size` modules; `true` = dark).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    /// Returns whether the module at `(row, col)` is dark (`true`) or light (`false`).
    pub fn get(&self, row: usize, col: usize) -> bool {
        self.modules[row * self.size + col]
    }
}

#[derive(Debug, Clone, Copy)]
struct VersionSpec {
    version: usize,
    ecc: EccLevel,
    data_codewords: usize,
    ec_per_block: usize,
    num_blocks: usize,
    alignment_center: Option<usize>,
}

impl VersionSpec {
    fn matrix_size(self) -> usize {
        21 + 4 * (self.version - 1)
    }

    /// Maximum Byte-mode payload length in bytes (Versions 1..=6 use 4-bit mode + 8-bit length).
    fn max_byte_capacity(self) -> usize {
        self.data_codewords - 2
    }
}

/// ISO/IEC 18004 Table 9 specs for Versions 1..=6 at ECC Level M (preferred for camera scanning).
const SPECS_M: [VersionSpec; MAX_QR_VERSION] = [
    VersionSpec { version: 1, ecc: EccLevel::M, data_codewords: 16, ec_per_block: 10, num_blocks: 1, alignment_center: None },
    VersionSpec { version: 2, ecc: EccLevel::M, data_codewords: 28, ec_per_block: 16, num_blocks: 1, alignment_center: Some(18) },
    VersionSpec { version: 3, ecc: EccLevel::M, data_codewords: 44, ec_per_block: 26, num_blocks: 1, alignment_center: Some(22) },
    VersionSpec { version: 4, ecc: EccLevel::M, data_codewords: 64, ec_per_block: 18, num_blocks: 2, alignment_center: Some(26) },
    VersionSpec { version: 5, ecc: EccLevel::M, data_codewords: 86, ec_per_block: 24, num_blocks: 2, alignment_center: Some(30) },
    VersionSpec { version: 6, ecc: EccLevel::M, data_codewords: 108, ec_per_block: 16, num_blocks: 4, alignment_center: Some(34) },
];

/// ISO/IEC 18004 Table 9 specs for Versions 1..=6 at ECC Level L.
const SPECS_L: [VersionSpec; MAX_QR_VERSION] = [
    VersionSpec { version: 1, ecc: EccLevel::L, data_codewords: 19, ec_per_block: 7, num_blocks: 1, alignment_center: None },
    VersionSpec { version: 2, ecc: EccLevel::L, data_codewords: 34, ec_per_block: 10, num_blocks: 1, alignment_center: Some(18) },
    VersionSpec { version: 3, ecc: EccLevel::L, data_codewords: 55, ec_per_block: 15, num_blocks: 1, alignment_center: Some(22) },
    VersionSpec { version: 4, ecc: EccLevel::L, data_codewords: 80, ec_per_block: 20, num_blocks: 1, alignment_center: Some(26) },
    VersionSpec { version: 5, ecc: EccLevel::L, data_codewords: 108, ec_per_block: 26, num_blocks: 1, alignment_center: Some(30) },
    VersionSpec { version: 6, ecc: EccLevel::L, data_codewords: 136, ec_per_block: 18, num_blocks: 2, alignment_center: Some(34) },
];

/// Maximum UTF-8 byte length supported by `encode_qr` (Version 6, ECC Level L).
pub const MAX_QR_BYTES: usize = 134;

/// Encodes `data` into a QR code matrix using ISO/IEC 18004 Byte Mode (Versions 1..=6).
///
/// Automatically selects the smallest version at ECC Level M (up to 106 bytes) and falls back
/// to Version 6 ECC Level L for 107..=134 bytes.
pub fn encode_qr(data: &str) -> Result<QrMatrix, String> {
    let bytes = data.as_bytes();
    if let Some(spec) = SPECS_M.iter().find(|s| bytes.len() <= s.max_byte_capacity()) {
        return Ok(encode_with_spec(bytes, *spec));
    }
    if let Some(spec) = SPECS_L.iter().find(|s| bytes.len() <= s.max_byte_capacity()) {
        return Ok(encode_with_spec(bytes, *spec));
    }
    Err(format!(
        "QR payload too long: {} bytes exceeds maximum {} bytes (Version 6-L)",
        bytes.len(),
        MAX_QR_BYTES
    ))
}

/// Encodes `data` into a QR code matrix at an explicit ECC level (`EccLevel::L` or `EccLevel::M`).
pub fn encode_qr_with_ecc(data: &str, ecc: EccLevel) -> Result<QrMatrix, String> {
    let bytes = data.as_bytes();
    let table = match ecc {
        EccLevel::L => &SPECS_L,
        EccLevel::M => &SPECS_M,
    };
    let spec = table
        .iter()
        .find(|s| bytes.len() <= s.max_byte_capacity())
        .ok_or_else(|| {
            format!(
                "QR payload too long for {:?}: {} bytes exceeds max {} bytes",
                ecc,
                bytes.len(),
                table[MAX_QR_VERSION - 1].max_byte_capacity()
            )
        })?;
    Ok(encode_with_spec(bytes, *spec))
}

fn encode_with_spec(bytes: &[u8], spec: VersionSpec) -> QrMatrix {
    let data_codewords = build_data_codewords(bytes, spec.data_codewords);
    let interleaved = interleave_with_ec(&data_codewords, spec);

    let size = spec.matrix_size();
    let mut base_modules = vec![false; size * size];
    let mut is_function = vec![false; size * size];

    place_function_patterns(&mut base_modules, &mut is_function, spec);
    place_data_bits(&mut base_modules, &is_function, size, &interleaved);

    // Evaluate all 8 mask patterns and select the one with the lowest ISO/IEC 18004 penalty.
    let mut best_modules = Vec::new();
    let mut best_penalty = u32::MAX;

    for mask in 0..8u8 {
        let mut candidate = base_modules.clone();
        apply_mask(&mut candidate, &is_function, size, mask);
        write_format_info(&mut candidate, size, spec.ecc, mask);
        let penalty = evaluate_penalty(&candidate, size);
        if penalty < best_penalty {
            best_penalty = penalty;
            best_modules = candidate;
        }
    }

    QrMatrix {
        size,
        modules: best_modules,
    }
}

/// Encodes byte-mode header (0100 + 8-bit length), payload bytes, terminator, and 0xEC/0x11 pad bytes.
fn build_data_codewords(bytes: &[u8], total_data_codewords: usize) -> Vec<u8> {
    let mut bits = Vec::with_capacity(total_data_codewords * 8);

    // Byte mode indicator: 0100 (4 bits)
    push_bits(&mut bits, 0b0100, 4);
    // Character count indicator: 8 bits for Versions 1..=9
    push_bits(&mut bits, bytes.len() as u32, 8);
    // Raw UTF-8 payload bytes
    for &b in bytes {
        push_bits(&mut bits, b as u32, 8);
    }

    // Terminator: up to 4 zero bits
    let capacity_bits = total_data_codewords * 8;
    let terminator_len = (capacity_bits - bits.len()).min(4);
    push_bits(&mut bits, 0, terminator_len);

    // Pad to byte boundary
    while bits.len() % 8 != 0 {
        bits.push(false);
    }

    // Pack bits into codewords
    let mut codewords = Vec::with_capacity(total_data_codewords);
    for chunk in bits.chunks_exact(8) {
        let mut byte = 0u8;
        for &bit in chunk {
            byte = (byte << 1) | u8::from(bit);
        }
        codewords.push(byte);
    }

    // Pad with alternating 0xEC and 0x11
    let mut toggle = false;
    while codewords.len() < total_data_codewords {
        codewords.push(if toggle { 0x11 } else { 0xEC });
        toggle = !toggle;
    }

    codewords
}

fn push_bits(out: &mut Vec<bool>, val: u32, count: usize) {
    for i in (0..count).rev() {
        out.push(((val >> i) & 1) != 0);
    }
}

/// Splits data into equal-sized blocks (true for all Versions 1..=6 L/M), computes GF(256)
/// Reed-Solomon EC codewords per block, and interleaves data then EC codewords.
fn interleave_with_ec(data: &[u8], spec: VersionSpec) -> Vec<u8> {
    let block_data_len = spec.data_codewords / spec.num_blocks;
    let generator = rs_generator_poly(spec.ec_per_block);

    let mut data_blocks: Vec<&[u8]> = Vec::with_capacity(spec.num_blocks);
    let mut ec_blocks: Vec<Vec<u8>> = Vec::with_capacity(spec.num_blocks);

    for b in 0..spec.num_blocks {
        let start = b * block_data_len;
        let block = &data[start..start + block_data_len];
        let ec = rs_compute_remainder(block, &generator);
        data_blocks.push(block);
        ec_blocks.push(ec);
    }

    let mut out = Vec::with_capacity(spec.data_codewords + spec.num_blocks * spec.ec_per_block);
    for i in 0..block_data_len {
        for block in &data_blocks {
            out.push(block[i]);
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            out.push(ec[i]);
        }
    }
    out
}

/// Multiplication in GF(256) modulo primitive polynomial 0x11D (`x^8 + x^4 + x^3 + x^2 + 1`).
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

/// Builds the Reed-Solomon generator polynomial of degree `degree`:
/// `g(x) = prod_{i=0}^{degree-1} (x - alpha^i)` with `alpha = 2`.
/// Returns coefficients in descending degree order, omitting the implicit leading `1`.
fn rs_generator_poly(degree: usize) -> Vec<u8> {
    let mut poly = vec![0u8; degree];
    poly[degree - 1] = 1;
    let mut root = 1u8;

    for _ in 0..degree {
        for j in 0..degree {
            poly[j] = gf_mul(poly[j], root);
            if j + 1 < degree {
                poly[j] ^= poly[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    poly
}

/// Computes `degree` Reed-Solomon error correction bytes for `data`.
fn rs_compute_remainder(data: &[u8], generator: &[u8]) -> Vec<u8> {
    let mut rem = vec![0u8; generator.len()];
    for &byte in data {
        let factor = byte ^ rem[0];
        rem.rotate_left(1);
        rem[generator.len() - 1] = 0;
        if factor != 0 {
            for (r, &g) in rem.iter_mut().zip(generator.iter()) {
                *r ^= gf_mul(g, factor);
            }
        }
    }
    rem
}

fn place_function_patterns(modules: &mut [bool], is_function: &mut [bool], spec: VersionSpec) {
    let size = spec.matrix_size();

    // 1. Finder patterns + 1-module separators at top-left, top-right, bottom-left.
    draw_finder(modules, is_function, size, 0, 0);
    draw_finder(modules, is_function, size, 0, size - 7);
    draw_finder(modules, is_function, size, size - 7, 0);

    // 2. Alignment pattern for Versions 2..=6.
    if let Some(c) = spec.alignment_center {
        draw_alignment(modules, is_function, size, c, c);
    }

    // 3. Timing patterns along row 6 and column 6.
    for i in 8..(size - 8) {
        let dark = (i % 2) == 0;
        set_function(modules, is_function, size, 6, i, dark);
        set_function(modules, is_function, size, i, 6, dark);
    }

    // 4. Reserve format information areas (values written after masking).
    for i in 0..=8 {
        if i != 6 {
            set_function(modules, is_function, size, 8, i, false);
            set_function(modules, is_function, size, i, 8, false);
        }
    }
    for i in (size - 8)..size {
        set_function(modules, is_function, size, 8, i, false);
    }
    for i in (size - 7)..size {
        set_function(modules, is_function, size, i, 8, false);
    }

    // 5. Dark module at (4 * version + 9, 8) = (size - 8, 8).
    set_function(modules, is_function, size, size - 8, 8, true);
}

fn set_function(
    modules: &mut [bool],
    is_function: &mut [bool],
    size: usize,
    row: usize,
    col: usize,
    dark: bool,
) {
    let idx = row * size + col;
    modules[idx] = dark;
    is_function[idx] = true;
}

fn draw_finder(
    modules: &mut [bool],
    is_function: &mut [bool],
    size: usize,
    top: usize,
    left: usize,
) {
    for dr in -1isize..=7 {
        for dc in -1isize..=7 {
            let r = top as isize + dr;
            let c = left as isize + dc;
            if r < 0 || c < 0 || r >= size as isize || c >= size as isize {
                continue;
            }
            let in_finder = (0..7).contains(&dr) && (0..7).contains(&dc);
            let dark = if in_finder {
                let outer = dr == 0 || dr == 6 || dc == 0 || dc == 6;
                let center = (2..=4).contains(&dr) && (2..=4).contains(&dc);
                outer || center
            } else {
                false // 1-module white separator
            };
            set_function(modules, is_function, size, r as usize, c as usize, dark);
        }
    }
}

fn draw_alignment(
    modules: &mut [bool],
    is_function: &mut [bool],
    size: usize,
    cy: usize,
    cx: usize,
) {
    for dr in -2isize..=2 {
        for dc in -2isize..=2 {
            let dist = dr.abs().max(dc.abs());
            let dark = dist != 1;
            set_function(
                modules,
                is_function,
                size,
                (cy as isize + dr) as usize,
                (cx as isize + dc) as usize,
                dark,
            );
        }
    }
}

/// Places codeword bits in the standard 2-column zigzag from bottom-right to left, skipping col 6.
fn place_data_bits(modules: &mut [bool], is_function: &[bool], size: usize, codewords: &[u8]) {
    let total_bits = codewords.len() * 8;
    let mut bit_idx = 0usize;
    let mut upward = true;
    let mut right = size as isize - 1;

    while right >= 1 {
        if right == 6 {
            right -= 1; // Skip vertical timing column
        }
        for step in 0..size {
            let row = if upward { size - 1 - step } else { step };
            for offset in 0..2isize {
                let col = (right - offset) as usize;
                let idx = row * size + col;
                if !is_function[idx] {
                    let bit = if bit_idx < total_bits {
                        let byte = codewords[bit_idx / 8];
                        let shift = 7 - (bit_idx % 8);
                        ((byte >> shift) & 1) != 0
                    } else {
                        false // Remainder bits (0 before masking)
                    };
                    modules[idx] = bit;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }
}

fn apply_mask(modules: &mut [bool], is_function: &[bool], size: usize, mask: u8) {
    for row in 0..size {
        for col in 0..size {
            let idx = row * size + col;
            if is_function[idx] {
                continue;
            }
            let invert = match mask {
                0 => (row + col) % 2 == 0,
                1 => row % 2 == 0,
                2 => col % 3 == 0,
                3 => (row + col) % 3 == 0,
                4 => ((row / 2) + (col / 3)) % 2 == 0,
                5 => ((row * col) % 2) + ((row * col) % 3) == 0,
                6 => (((row * col) % 2) + ((row * col) % 3)) % 2 == 0,
                7 => (((row + col) % 2) + ((row * col) % 3)) % 2 == 0,
                _ => false,
            };
            if invert {
                modules[idx] = !modules[idx];
            }
        }
    }
}

/// Computes the 15-bit BCH(15,5) format information word XORed with `0x5412`.
pub(crate) fn compute_format_bits(ecc: EccLevel, mask: u8) -> u16 {
    let data = (ecc.format_bits() << 3) | u16::from(mask & 0b111);
    let mut rem = data << 10;
    for i in (0..5).rev() {
        if (rem & (1 << (i + 10))) != 0 {
            rem ^= 0x537 << i;
        }
    }
    ((data << 10) | rem) ^ 0x5412
}

/// Writes the 15-bit format information into both copies per ISO/IEC 18004 Figure 25.
fn write_format_info(modules: &mut [bool], size: usize, ecc: EccLevel, mask: u8) {
    let bits = compute_format_bits(ecc, mask);
    let bit = |i: usize| -> bool { ((bits >> i) & 1) != 0 };

    // Copy 1: around top-left finder (bit 14 at (8,0) .. bit 0 at (0,8))
    for i in 0..6 {
        modules[8 * size + i] = bit(14 - i);
    }
    modules[8 * size + 7] = bit(8);
    modules[8 * size + 8] = bit(7);
    modules[7 * size + 8] = bit(6);
    for i in 0..6 {
        modules[(5 - i) * size + 8] = bit(5 - i);
    }

    // Copy 2: bottom-left vertical (bit 14 at (size-1, 8) .. bit 8 at (size-7, 8))
    // and top-right horizontal (bit 7 at (8, size-8) .. bit 0 at (8, size-1)).
    for i in 0..7 {
        modules[(size - 1 - i) * size + 8] = bit(14 - i);
    }
    for i in 0..8 {
        modules[8 * size + (size - 8 + i)] = bit(7 - i);
    }
}

/// Standard ISO/IEC 18004 4-rule mask penalty score.
fn evaluate_penalty(modules: &[bool], size: usize) -> u32 {
    let mut penalty = 0u32;

    // Rule 1: runs of 5+ same-color modules in rows and columns.
    for row in 0..size {
        penalty += line_run_penalty((0..size).map(|c| modules[row * size + c]));
    }
    for col in 0..size {
        penalty += line_run_penalty((0..size).map(|r| modules[r * size + col]));
    }

    // Rule 2: 2x2 blocks of same-color modules.
    for row in 0..(size - 1) {
        for col in 0..(size - 1) {
            let c = modules[row * size + col];
            if c == modules[row * size + col + 1]
                && c == modules[(row + 1) * size + col]
                && c == modules[(row + 1) * size + col + 1]
            {
                penalty += 3;
            }
        }
    }

    // Rule 3: finder-like 1:1:3:1:1 patterns with 4 light modules on either side.
    const P1: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
    const P2: [bool; 11] = [false, false, false, false, true, false, true, true, true, false, true];
    for row in 0..size {
        for col in 0..=(size - 11) {
            let slice = &modules[row * size + col..row * size + col + 11];
            if slice == P1 || slice == P2 {
                penalty += 40;
            }
        }
    }
    for col in 0..size {
        for row in 0..=(size - 11) {
            let mut m1 = true;
            let mut m2 = true;
            for k in 0..11 {
                let v = modules[(row + k) * size + col];
                if v != P1[k] {
                    m1 = false;
                }
                if v != P2[k] {
                    m2 = false;
                }
            }
            if m1 || m2 {
                penalty += 40;
            }
        }
    }

    // Rule 4: balance of dark modules relative to 50%.
    let dark = modules.iter().filter(|&&m| m).count();
    let total = modules.len();
    let k = ((dark * 20).abs_diff(total * 10)) / total;
    penalty += (k as u32) * 10;

    penalty
}

fn line_run_penalty(mut iter: impl Iterator<Item = bool>) -> u32 {
    let Some(mut prev) = iter.next() else {
        return 0;
    };
    let mut run = 1u32;
    let mut score = 0u32;
    for cur in iter {
        if cur == prev {
            run += 1;
        } else {
            if run >= 5 {
                score += 3 + (run - 5);
            }
            prev = cur;
            run = 1;
        }
    }
    if run >= 5 {
        score += 3 + (run - 5);
    }
    score
}

// ---------------------------------------------------------------------------
// Local LAN HTTP File Share Server
// ---------------------------------------------------------------------------

static TOKEN_COUNTER: AtomicU64 = AtomicU64::new(1);

/// Discovers the machine's primary LAN IPv4 address using a non-sending UDP socket.
/// Falls back to `"127.0.0.1"` when offline or no route is available.
pub fn detect_local_lan_ip() -> String {
    let Ok(sock) = UdpSocket::bind("0.0.0.0:0") else {
        return "127.0.0.1".to_string();
    };
    if sock.connect("8.8.8.8:80").is_err() {
        return "127.0.0.1".to_string();
    }
    match sock.local_addr() {
        Ok(addr) => addr.ip().to_string(),
        Err(_) => "127.0.0.1".to_string(),
    }
}

/// Percent-encodes a filename segment for safe use in a URL path.
pub fn url_encode_filename(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for &b in name.as_bytes() {
        let unreserved = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~');
        if unreserved {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

/// Sanitizes a filename for the quoted ASCII `filename="..."` parameter in `Content-Disposition`.
fn sanitize_disposition_filename(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_graphic() && !matches!(ch, '"' | '\\' | ';') {
                ch
            } else if ch == ' ' {
                ' '
            } else {
                '_'
            }
        })
        .collect()
}

/// Formats the HTTP/1.1 200 OK download response headers for a shared file.
pub fn format_download_headers(filename: &str, file_size: u64) -> String {
    let safe_ascii = sanitize_disposition_filename(filename);
    let encoded = url_encode_filename(filename);
    format!(
        "HTTP/1.1 200 OK\r\n\
         Content-Type: application/octet-stream\r\n\
         Content-Disposition: attachment; filename=\"{safe_ascii}\"; filename*=UTF-8''{encoded}\r\n\
         Content-Length: {file_size}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\
         \r\n"
    )
}

/// Result of parsing and validating an incoming HTTP request line against the active share route.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestCheck {
    Get,
    Head,
    NotFound,
    MethodNotAllowed,
}

/// Validates an HTTP request line (`GET /<token>/<url_encoded_filename> HTTP/1.1`) using
/// constant-time token comparison.
pub fn verify_request_line(
    request_line: &str,
    expected_token: &str,
    expected_encoded_filename: &str,
) -> RequestCheck {
    let mut parts = request_line.trim().split_whitespace();
    let Some(method) = parts.next() else {
        return RequestCheck::NotFound;
    };
    let Some(raw_target) = parts.next() else {
        return RequestCheck::NotFound;
    };
    let Some(version) = parts.next() else {
        return RequestCheck::NotFound;
    };
    if !version.starts_with("HTTP/") {
        return RequestCheck::NotFound;
    }

    let check = match method {
        "GET" => RequestCheck::Get,
        "HEAD" => RequestCheck::Head,
        _ => return RequestCheck::MethodNotAllowed,
    };

    let path = raw_target.split('?').next().unwrap_or("");
    let Some(rest) = path.strip_prefix('/') else {
        return RequestCheck::NotFound;
    };
    let Some((req_token, req_file)) = rest.split_once('/') else {
        return RequestCheck::NotFound;
    };

    if constant_time_eq(req_token.as_bytes(), expected_token.as_bytes())
        && req_file == expected_encoded_filename
    {
        check
    } else {
        RequestCheck::NotFound
    }
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

/// Generates an unguessable 8-character lowercase hex token without external crates.
fn generate_token() -> String {
    let mut hasher = RandomState::new().build_hasher();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    hasher.write_u128(nanos);
    hasher.write_u32(std::process::id());
    hasher.write_u64(TOKEN_COUNTER.fetch_add(1, Ordering::Relaxed));
    let val = hasher.finish();
    format!("{:08x}", (val ^ (val >> 32)) as u32)
}

/// Active ephemeral LAN file share session. Dropping or calling `stop()` closes the server.
pub struct ShareSession {
    pub url: String,
    pub qr: QrMatrix,
    pub filename: String,
    pub file_size: u64,
    pub expires_at: Instant,
    pub(crate) stop_tx: Option<oneshot::Sender<()>>,
}

impl ShareSession {
    /// Stops the background HTTP listener immediately.
    pub fn stop(&mut self) {
        if let Some(tx) = self.stop_tx.take() {
            let _ = tx.send(());
        }
    }

    /// Returns `true` if the session has passed its expiration timestamp.
    pub fn is_expired(&self) -> bool {
        Instant::now() >= self.expires_at
    }

    /// Remaining time before automatic expiration.
    pub fn remaining(&self) -> Duration {
        self.expires_at.saturating_duration_since(Instant::now())
    }
}

impl Drop for ShareSession {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Lightweight ephemeral LAN HTTP server for AirDrop-style QR file sharing.
pub struct LocalShareServer;

impl LocalShareServer {
    /// Starts sharing a single local file on an ephemeral LAN port for `DEFAULT_SHARE_TTL` (5 min).
    pub async fn start_file_share(path: impl AsRef<Path>) -> Result<ShareSession, String> {
        Self::start_file_share_with_ttl(path, DEFAULT_SHARE_TTL).await
    }

    /// Starts sharing a single local file on an ephemeral LAN port with a custom TTL.
    pub async fn start_file_share_with_ttl(
        path: impl AsRef<Path>,
        ttl: Duration,
    ) -> Result<ShareSession, String> {
        let path = path.as_ref().to_path_buf();
        let meta = std::fs::metadata(&path)
            .map_err(|e| format!("Cannot read shared file metadata: {e}"))?;
        if !meta.is_file() {
            return Err("Shared path must be a regular file".to_string());
        }
        let file_size = meta.len();
        let filename = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty())
            .unwrap_or("file")
            .to_string();

        let listener = TcpListener::bind("0.0.0.0:0")
            .await
            .map_err(|e| format!("Failed to bind local share server: {e}"))?;
        let port = listener
            .local_addr()
            .map_err(|e| format!("Failed to read bound port: {e}"))?
            .port();

        let ip = detect_local_lan_ip();
        let token = generate_token();
        let encoded_name = choose_url_filename(&ip, port, &token, &filename);
        let url = format!("http://{ip}:{port}/{token}/{encoded_name}");
        let qr = encode_qr(&url)?;

        let expires_at = Instant::now() + ttl;
        let (stop_tx, stop_rx) = oneshot::channel::<()>();

        let serve_cfg = ServeConfig {
            path,
            filename: filename.clone(),
            file_size,
            token,
            encoded_name,
        };

        tokio::spawn(run_share_loop(listener, serve_cfg, ttl, stop_rx));

        Ok(ShareSession {
            url,
            qr,
            filename,
            file_size,
            expires_at,
            stop_tx: Some(stop_tx),
        })
    }
}

/// Ensures the URL path segment fits within the Version 6 QR limit while preserving the original
/// filename in the `Content-Disposition` header.
fn choose_url_filename(ip: &str, port: u16, token: &str, filename: &str) -> String {
    let encoded = url_encode_filename(filename);
    let prefix_len = format!("http://{ip}:{port}/{token}/").len();
    if prefix_len + encoded.len() <= MAX_QR_BYTES {
        encoded
    } else {
        "file".to_string()
    }
}

#[derive(Clone)]
struct ServeConfig {
    path: PathBuf,
    filename: String,
    file_size: u64,
    token: String,
    encoded_name: String,
}

async fn run_share_loop(
    listener: TcpListener,
    cfg: ServeConfig,
    ttl: Duration,
    mut stop_rx: oneshot::Receiver<()>,
) {
    let sleep = tokio::time::sleep(ttl);
    tokio::pin!(sleep);

    loop {
        tokio::select! {
            _ = &mut sleep => break,
            _ = &mut stop_rx => break,
            accepted = listener.accept() => {
                let Ok((stream, _peer)) = accepted else {
                    break;
                };
                let conn_cfg = cfg.clone();
                tokio::spawn(async move {
                    let _ = handle_connection(stream, conn_cfg).await;
                });
            }
        }
    }
}

async fn handle_connection(mut stream: TcpStream, cfg: ServeConfig) -> std::io::Result<()> {
    // Read HTTP request header with a bounded buffer and timeout.
    let mut buf = [0u8; 4096];
    let n = match tokio::time::timeout(Duration::from_secs(10), stream.read(&mut buf)).await {
        Ok(Ok(n)) if n > 0 => n,
        _ => return Ok(()),
    };

    let req = String::from_utf8_lossy(&buf[..n]);
    let request_line = req.lines().next().unwrap_or("");

    match verify_request_line(request_line, &cfg.token, &cfg.encoded_name) {
        RequestCheck::Get => {
            let headers = format_download_headers(&cfg.filename, cfg.file_size);
            stream.write_all(headers.as_bytes()).await?;
            stream_file(&mut stream, &cfg.path).await?;
            stream.shutdown().await?;
        }
        RequestCheck::Head => {
            let headers = format_download_headers(&cfg.filename, cfg.file_size);
            stream.write_all(headers.as_bytes()).await?;
            stream.shutdown().await?;
        }
        RequestCheck::MethodNotAllowed => {
            stream
                .write_all(
                    b"HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await?;
            stream.shutdown().await?;
        }
        RequestCheck::NotFound => {
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await?;
            stream.shutdown().await?;
        }
    }
    Ok(())
}

/// Streams a local file to `stream` in 64 KiB chunks without loading the entire file into RAM.
async fn stream_file(stream: &mut TcpStream, path: &Path) -> std::io::Result<()> {
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        stream.write_all(&chunk[..read]).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_finder_at(qr: &QrMatrix, top: usize, left: usize) {
        for dr in 0..7 {
            for dc in 0..7 {
                let outer = dr == 0 || dr == 6 || dc == 0 || dc == 6;
                let center = (2..=4).contains(&dr) && (2..=4).contains(&dc);
                let expected = outer || center;
                assert_eq!(
                    qr.get(top + dr, left + dc),
                    expected,
                    "finder mismatch at ({}, {}) for origin ({top}, {left})",
                    top + dr,
                    left + dc
                );
            }
        }
    }

    #[test]
    fn qr_v1_dimensions_and_finder_patterns() {
        let qr = encode_qr("hello").expect("short string should encode in V1");
        assert_eq!(qr.size, 21);
        assert_eq!(qr.modules.len(), 21 * 21);
        assert_finder_at(&qr, 0, 0);
        assert_finder_at(&qr, 0, 14);
        assert_finder_at(&qr, 14, 0);
        // Dark module at (size - 8, 8) = (13, 8)
        assert!(qr.get(13, 8));
        // Timing pattern sample
        assert!(qr.get(6, 8));
        assert!(!qr.get(6, 9));
        assert!(qr.get(8, 6));
        assert!(!qr.get(9, 6));
    }

    #[test]
    fn qr_format_bits_match_iso_18004_reference() {
        // ISO/IEC 18004 Annex C: ECC Level L + Mask 0 => 111011111000100 (0x77C4)
        assert_eq!(compute_format_bits(EccLevel::L, 0), 0x77C4);
        // ECC Level M + Mask 0 => 101010000010010 (0x5412)
        assert_eq!(compute_format_bits(EccLevel::M, 0), 0x5412);
    }

    #[test]
    fn qr_reed_solomon_matches_known_iso_vector() {
        // ISO/IEC 18004 Annex I / standard V1-M "HELLO WORLD" (16 data codewords, 10 EC bytes)
        let data: [u8; 16] = [
            32, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236, 17, 236, 17,
        ];
        let gen = rs_generator_poly(10);
        let ec = rs_compute_remainder(&data, &gen);
        assert_eq!(ec, vec![196, 35, 39, 119, 235, 215, 231, 226, 93, 23]);
    }

    #[test]
    fn qr_encodes_short_and_90_char_lan_urls() {
        let short_url = "http://192.168.1.42:54321/a1b2c3d4/report.pdf";
        let qr_short = encode_qr(short_url).expect("short LAN URL should encode");
        // 45 bytes -> V4-M (33x33)
        assert_eq!(qr_short.size, 33);
        assert_finder_at(&qr_short, 0, 0);
        assert_finder_at(&qr_short, 0, 26);
        assert_finder_at(&qr_short, 26, 0);
        // V4 alignment pattern center at (26, 26)
        assert!(qr_short.get(26, 26));
        assert!(!qr_short.get(25, 25));
        assert!(qr_short.get(24, 24));

        let long_url = "http://192.168.1.142:54321/a1b2c3d4/quarterly_financial_report_final_v2_2026_signed.pdf";
        assert_eq!(long_url.len(), 87);
        let qr_long = encode_qr(long_url).expect("87-char LAN URL should encode in V6-M");
        assert_eq!(qr_long.size, 41);
        assert_eq!(qr_long.modules.len(), 41 * 41);
        assert_finder_at(&qr_long, 0, 0);
        assert_finder_at(&qr_long, 0, 34);
        assert_finder_at(&qr_long, 34, 0);
        assert!(qr_long.get(34, 34));
    }

    #[test]
    fn qr_fallback_to_v6_l_and_rejects_oversized_input() {
        let payload_120 = "a".repeat(120);
        let qr = encode_qr(&payload_120).expect("120 bytes should fit in V6-L");
        assert_eq!(qr.size, 41);

        let oversized = "x".repeat(MAX_QR_BYTES + 1);
        let err = encode_qr(&oversized).expect_err("oversized payload must return Err");
        assert!(err.contains("too long"));
    }

    #[test]
    fn url_encoding_and_http_headers_formatting() {
        assert_eq!(url_encode_filename("my report (2026).pdf"), "my%20report%20%282026%29.pdf");
        let headers = format_download_headers("my \"report\".pdf", 4096);
        assert!(headers.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(headers.contains("Content-Type: application/octet-stream\r\n"));
        assert!(headers.contains("Content-Disposition: attachment; filename=\"my _report_.pdf\""));
        assert!(headers.contains("filename*=UTF-8''my%20%22report%22.pdf"));
        assert!(headers.contains("Content-Length: 4096\r\n"));
        assert!(headers.ends_with("\r\n\r\n"));
    }

    #[test]
    fn request_line_token_and_path_verification() {
        assert_eq!(
            verify_request_line("GET /a1b2c3d4/report.pdf HTTP/1.1", "a1b2c3d4", "report.pdf"),
            RequestCheck::Get
        );
        assert_eq!(
            verify_request_line("HEAD /a1b2c3d4/report.pdf HTTP/1.1", "a1b2c3d4", "report.pdf"),
            RequestCheck::Head
        );
        assert_eq!(
            verify_request_line("GET /wrongtok/report.pdf HTTP/1.1", "a1b2c3d4", "report.pdf"),
            RequestCheck::NotFound
        );
        assert_eq!(
            verify_request_line("GET /a1b2c3d4/other.pdf HTTP/1.1", "a1b2c3d4", "report.pdf"),
            RequestCheck::NotFound
        );
        assert_eq!(
            verify_request_line("POST /a1b2c3d4/report.pdf HTTP/1.1", "a1b2c3d4", "report.pdf"),
            RequestCheck::MethodNotAllowed
        );
    }

    #[tokio::test]
    async fn local_share_server_streams_file_and_rejects_bad_token() {
        let tmp_dir = std::env::temp_dir();
        let file_path = tmp_dir.join(format!("neux_qr_share_test_{}.txt", std::process::id()));
        let payload = b"Hello from Neux Local QR Share!";
        std::fs::write(&file_path, payload).expect("write temp test file");

        let mut session = LocalShareServer::start_file_share_with_ttl(&file_path, Duration::from_secs(30))
            .await
            .expect("start share session");

        assert_eq!(session.file_size, payload.len() as u64);
        assert!(!session.is_expired());
        assert!(session.qr.size >= 21);

        // Extract port and path from session.url (`http://<ip>:<port>/<token>/<name>`).
        let after_scheme = session.url.strip_prefix("http://").unwrap();
        let (host_port, req_path) = after_scheme.split_once('/').unwrap();
        let port: u16 = host_port.rsplit_once(':').unwrap().1.parse().unwrap();

        // 1. Valid GET downloads exact file bytes.
        let mut client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        let req = format!("GET /{req_path} HTTP/1.1\r\nHost: localhost\r\n\r\n");
        client.write_all(req.as_bytes()).await.unwrap();
        let mut resp = Vec::new();
        client.read_to_end(&mut resp).await.unwrap();
        let resp_str = String::from_utf8_lossy(&resp);
        assert!(resp_str.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(resp_str.contains("Content-Disposition: attachment;"));
        assert!(resp.ends_with(payload));

        // 2. Invalid token returns 404 Not Found.
        let mut bad_client = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        bad_client
            .write_all(b"GET /00000000/wrong.txt HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .await
            .unwrap();
        let mut bad_resp = Vec::new();
        bad_client.read_to_end(&mut bad_resp).await.unwrap();
        assert!(String::from_utf8_lossy(&bad_resp).starts_with("HTTP/1.1 404 Not Found"));

        session.stop();
        let _ = std::fs::remove_file(&file_path);
    }

    #[test]
    fn request_line_rejects_wrong_tokens_and_malformed_lines() {
        let check = |line: &str| verify_request_line(line, "a1b2c3d4", "report.pdf");

        // Wrong tokens: shorter, longer, prefixed, suffixed, empty, case-changed.
        for line in [
            "GET /a1b2c3d/report.pdf HTTP/1.1",
            "GET /a1b2c3d4e/report.pdf HTTP/1.1",
            "GET /xa1b2c3d4/report.pdf HTTP/1.1",
            "GET /a1b2c3d4x/report.pdf HTTP/1.1",
            "GET /A1B2C3D4/report.pdf HTTP/1.1",
            "GET //report.pdf HTTP/1.1",
            "GET /report.pdf HTTP/1.1",
            "GET /a1b2c3d4 HTTP/1.1",
            "GET /a1b2c3d4/ HTTP/1.1",
            "GET /a1b2c3d4/sub/report.pdf HTTP/1.1",
            "GET a1b2c3d4/report.pdf HTTP/1.1",
            "GET /a1b2c3d4/report.pdf",
            "GET /a1b2c3d4/report.pdf FTP/1.1",
            "",
            "   ",
            "GET",
            "GET /a1b2c3d4/report.pdf",
        ] {
            assert_eq!(check(line), RequestCheck::NotFound, "{line:?}");
        }

        // Non-GET/HEAD methods are rejected as method-not-allowed.
        for line in [
            "POST /a1b2c3d4/report.pdf HTTP/1.1",
            "PUT /a1b2c3d4/report.pdf HTTP/1.1",
            "DELETE /a1b2c3d4/report.pdf HTTP/1.1",
            "OPTIONS /a1b2c3d4/report.pdf HTTP/1.1",
            "get /a1b2c3d4/report.pdf HTTP/1.1",
        ] {
            assert_eq!(check(line), RequestCheck::MethodNotAllowed, "{line:?}");
        }

        // Surrounding whitespace and query strings are tolerated.
        assert_eq!(check("  GET /a1b2c3d4/report.pdf HTTP/1.1  "), RequestCheck::Get);
        assert_eq!(check("GET /a1b2c3d4/report.pdf?download=1 HTTP/1.1"), RequestCheck::Get);
        assert_eq!(check("HEAD /a1b2c3d4/report.pdf?x=1 HTTP/1.1"), RequestCheck::Head);
        assert_eq!(
            verify_request_line("GET /tok/my%20report.pdf HTTP/1.1", "tok", "my%20report.pdf"),
            RequestCheck::Get
        );
        assert_eq!(
            verify_request_line("GET /tok/my report.pdf HTTP/1.1", "tok", "my%20report.pdf"),
            RequestCheck::NotFound
        );
    }

    #[test]
    fn request_line_blocks_path_traversal_attempts() {
        for line in [
            "GET /a1b2c3d4/../secret.txt HTTP/1.1",
            "GET /a1b2c3d4/..%2fsecret.txt HTTP/1.1",
            "GET /a1b2c3d4/%2e%2e%2fsecret.txt HTTP/1.1",
            "GET /a1b2c3d4/%2E%2E/secret.txt HTTP/1.1",
            "GET /a1b2c3d4/..\\secret.txt HTTP/1.1",
            "GET /a1b2c3d4/./report.pdf HTTP/1.1",
            "GET /a1b2c3d4/report.pdf/../../secret.txt HTTP/1.1",
            "GET /a1b2c3d4/report.pdf%00.txt HTTP/1.1",
            "GET /../a1b2c3d4/report.pdf HTTP/1.1",
            "GET /a1b2c3d4/.. HTTP/1.1",
        ] {
            assert_eq!(
                verify_request_line(line, "a1b2c3d4", "report.pdf"),
                RequestCheck::NotFound,
                "{line:?}"
            );
        }
    }

    #[test]
    fn share_session_expiry_remaining_and_stop_signal() {
        let qr = encode_qr("http://127.0.0.1:1/tok/f").unwrap();
        let make = |expires_at: Instant, stop_tx: Option<oneshot::Sender<()>>| ShareSession {
            url: "http://127.0.0.1:1/tok/f".to_string(),
            qr: qr.clone(),
            filename: "f".to_string(),
            file_size: 0,
            expires_at,
            stop_tx,
        };

        let expired = make(Instant::now() - Duration::from_secs(5), None);
        assert!(expired.is_expired());
        assert_eq!(expired.remaining(), Duration::ZERO);

        let boundary = make(Instant::now(), None);
        assert!(boundary.is_expired());
        assert_eq!(boundary.remaining(), Duration::ZERO);

        let active = make(Instant::now() + Duration::from_secs(60), None);
        assert!(!active.is_expired());
        let remaining = active.remaining();
        assert!(remaining > Duration::ZERO && remaining <= Duration::from_secs(60));

        let (tx, mut rx) = oneshot::channel::<()>();
        let mut session = make(Instant::now() + Duration::from_secs(60), Some(tx));
        session.stop();
        assert!(rx.try_recv().is_ok(), "stop() must signal the server loop");
        session.stop(); // idempotent once the sender is consumed
    }

    #[test]
    fn url_filename_falls_back_when_qr_budget_is_exceeded() {
        assert_eq!(choose_url_filename("192.168.1.2", 8080, "a1b2c3d4", "report.pdf"), "report.pdf");
        assert_eq!(
            choose_url_filename("192.168.1.2", 8080, "a1b2c3d4", "my report.pdf"),
            "my%20report.pdf"
        );
        let long_name = "a".repeat(120);
        assert_eq!(choose_url_filename("192.168.1.2", 8080, "a1b2c3d4", &long_name), "file");
    }
}
