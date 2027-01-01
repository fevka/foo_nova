//! QR code encoder for the phone remote address: byte mode, error correction level M,
//! versions 1-10 (up to 213 bytes). Follows ISO/IEC 18004; the layout steps are the usual ones
//! (function patterns, zigzag data placement, eight masks scored by the four penalty rules).

/// A finished symbol: `size` × `size` modules, true = dark. No quiet zone.
pub struct Qr {
    pub size: usize,
    dark: Vec<bool>,
}

// level M, versions 1..=10
const ECC_PER_BLOCK: [usize; 10] = [10, 16, 26, 18, 24, 16, 18, 22, 22, 26];
const BLOCKS: [usize; 10] = [1, 1, 1, 2, 2, 4, 4, 4, 5, 5];
const MAX_VERSION: usize = 10;

impl Qr {
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.dark[y * self.size + x]
    }

    /// Encodes `text` as bytes in the smallest version that holds it; None when it is too long.
    pub fn encode(text: &str) -> Option<Qr> {
        let data = text.as_bytes();
        let ver = (1..=MAX_VERSION).find(|&v| 4 + count_bits(v) + data.len() * 8 <= data_codewords(v) * 8)?;
        // bit stream: mode 0100, count, bytes, terminator, pad to a byte, pad codewords
        let cap = data_codewords(ver) * 8;
        let mut bits: Vec<bool> = Vec::with_capacity(cap);
        let push = |bits: &mut Vec<bool>, v: usize, n: usize| (0..n).rev().for_each(|i| bits.push((v >> i) & 1 != 0));
        push(&mut bits, 4, 4);
        push(&mut bits, data.len(), count_bits(ver));
        data.iter().for_each(|&b| push(&mut bits, b as usize, 8));
        let term = (cap - bits.len()).min(4);
        push(&mut bits, 0, term);
        let fill = (8 - bits.len() % 8) % 8;
        push(&mut bits, 0, fill);
        let mut pad = [0xEC, 0x11].into_iter().cycle();
        while bits.len() < cap {
            push(&mut bits, pad.next().unwrap_or(0), 8);
        }
        let bytes: Vec<u8> = bits.chunks(8).map(|c| c.iter().fold(0u8, |a, &b| a << 1 | b as u8)).collect();
        let cw = add_ecc_and_interleave(&bytes, ver);

        let size = ver * 4 + 17;
        let mut q = Qr { size, dark: vec![false; size * size] };
        let mut func = vec![false; size * size];
        q.draw_function_patterns(ver, &mut func);
        q.draw_codewords(&cw, &func);
        // the mask with the lowest penalty
        let mut best = (i32::MAX, 0u8);
        for mask in 0..8u8 {
            q.apply_mask(mask, &func);
            q.draw_format(mask);
            let p = q.penalty();
            if p < best.0 {
                best = (p, mask);
            }
            q.apply_mask(mask, &func); // XOR again undoes it
        }
        q.apply_mask(best.1, &func);
        q.draw_format(best.1);
        Some(q)
    }

    fn set(&mut self, x: usize, y: usize, dark: bool, func: &mut [bool]) {
        self.dark[y * self.size + x] = dark;
        func[y * self.size + x] = true;
    }

    fn draw_function_patterns(&mut self, ver: usize, func: &mut [bool]) {
        let n = self.size;
        for i in 0..n {
            self.set(6, i, i % 2 == 0, func);
            self.set(i, 6, i % 2 == 0, func);
        }
        // finders with their light separators
        for (cx, cy) in [(3i32, 3i32), (n as i32 - 4, 3), (3, n as i32 - 4)] {
            for dy in -4..=4i32 {
                for dx in -4..=4i32 {
                    let (x, y) = (cx + dx, cy + dy);
                    if (0..n as i32).contains(&x) && (0..n as i32).contains(&y) {
                        let d = dx.abs().max(dy.abs());
                        self.set(x as usize, y as usize, d != 2 && d != 4, func);
                    }
                }
            }
        }
        let pos = align_positions(ver);
        let last = pos.len().wrapping_sub(1);
        for (i, &ax) in pos.iter().enumerate() {
            for (j, &ay) in pos.iter().enumerate() {
                if (i == 0 && j == 0) || (i == 0 && j == last) || (i == last && j == 0) {
                    continue; // under a finder
                }
                for dy in -2..=2i32 {
                    for dx in -2..=2i32 {
                        self.set((ax as i32 + dx) as usize, (ay as i32 + dy) as usize, dx.abs().max(dy.abs()) != 1, func);
                    }
                }
            }
        }
        // reserve the format areas (written for real after masking) and the dark module
        for i in (0..9).filter(|&i| i != 6) {
            self.set(8, i, false, func);
            self.set(i, 8, false, func);
        }
        for i in 0..8 {
            self.set(n - 1 - i, 8, false, func);
            self.set(8, n - 1 - i, false, func);
        }
        self.set(8, n - 8, true, func);
        if ver >= 7 {
            let bits = version_bits(ver);
            for i in 0..18 {
                let d = (bits >> i) & 1 != 0;
                let (a, b) = (n - 11 + i % 3, i / 3);
                self.set(a, b, d, func);
                self.set(b, a, d, func);
            }
        }
    }

    /// Writes the 15 format bits (level M) for `mask` in both copies.
    fn draw_format(&mut self, mask: u8) {
        let bits = format_bits(mask);
        let n = self.size;
        let mut put = |x: usize, y: usize, i: usize| self.dark[y * n + x] = (bits >> i) & 1 != 0;
        for i in 0..6 {
            put(8, i, i);
        }
        put(8, 7, 6);
        put(8, 8, 7);
        put(7, 8, 8);
        for i in 9..15 {
            put(14 - i, 8, i);
        }
        for i in 0..8 {
            put(n - 1 - i, 8, i);
        }
        for i in 8..15 {
            put(8, n - 15 + i, i);
        }
    }

    /// Zigzag placement: two-module columns from the right, alternating up and down, skipping column 6.
    fn draw_codewords(&mut self, cw: &[u8], func: &[bool]) {
        let n = self.size;
        let total = cw.len() * 8;
        let mut i = 0;
        let mut right = n as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..n {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let up = (right + 1) & 2 == 0;
                    let y = if up { n - 1 - vert } else { vert };
                    if !func[y * n + x] && i < total {
                        self.dark[y * n + x] = (cw[i >> 3] >> (7 - (i & 7))) & 1 != 0;
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
    }

    fn apply_mask(&mut self, mask: u8, func: &[bool]) {
        let n = self.size;
        for y in 0..n {
            for x in 0..n {
                let inv = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => (x / 3 + y / 2) % 2 == 0,
                    5 => x * y % 2 + x * y % 3 == 0,
                    6 => (x * y % 2 + x * y % 3) % 2 == 0,
                    _ => ((x + y) % 2 + x * y % 3) % 2 == 0,
                };
                if inv && !func[y * n + x] {
                    self.dark[y * n + x] ^= true;
                }
            }
        }
    }

    /// The four penalty rules of the standard (runs, 2×2 blocks, finder-like patterns, balance).
    fn penalty(&self) -> i32 {
        let n = self.size;
        let mut p = 0i32;
        const F1: [bool; 11] = [true, false, true, true, true, false, true, false, false, false, false];
        const F2: [bool; 11] = [false, false, false, false, true, false, true, true, true, false, true];
        for horiz in [true, false] {
            let at = |a: usize, b: usize| if horiz { self.get(b, a) } else { self.get(a, b) };
            for a in 0..n {
                let mut run = 1;
                for b in 1..=n {
                    if b < n && at(a, b) == at(a, b - 1) {
                        run += 1;
                    } else {
                        if run >= 5 {
                            p += 3 + run - 5;
                        }
                        run = 1;
                    }
                }
                for b in 0..n.saturating_sub(10) {
                    let w = |k: usize| at(a, b + k);
                    if (0..11).all(|k| w(k) == F1[k]) || (0..11).all(|k| w(k) == F2[k]) {
                        p += 40;
                    }
                }
            }
        }
        for y in 0..n - 1 {
            for x in 0..n - 1 {
                let c = self.get(x, y);
                if c == self.get(x + 1, y) && c == self.get(x, y + 1) && c == self.get(x + 1, y + 1) {
                    p += 3;
                }
            }
        }
        let total = (n * n) as i32;
        let dark = self.dark.iter().filter(|&&d| d).count() as i32;
        let k = ((dark * 20 - total * 10).abs() + total - 1) / total - 1;
        p + k.max(0) * 10
    }
}

fn count_bits(ver: usize) -> usize {
    if ver < 10 {
        8
    } else {
        16
    }
}

/// Modules left for data and EC after the function patterns.
fn raw_modules(ver: usize) -> usize {
    let mut r = (16 * ver + 128) * ver + 64;
    if ver >= 2 {
        let na = ver / 7 + 2;
        r -= (25 * na - 10) * na - 55;
        if ver >= 7 {
            r -= 36;
        }
    }
    r
}

fn data_codewords(ver: usize) -> usize {
    raw_modules(ver) / 8 - ECC_PER_BLOCK[ver - 1] * BLOCKS[ver - 1]
}

fn align_positions(ver: usize) -> Vec<usize> {
    if ver == 1 {
        return Vec::new();
    }
    let na = ver / 7 + 2;
    let step = (ver * 8 + na * 3 + 5) / (na * 4 - 4) * 2;
    let size = ver * 4 + 17;
    let mut r: Vec<usize> = (0..na - 1).map(|i| size - 7 - i * step).collect();
    r.push(6);
    r.reverse();
    r
}

/// 15-bit format word for level M (bits 00) and `mask`: BCH(15,5) with 0x537, XOR 0x5412.
fn format_bits(mask: u8) -> u32 {
    format_word(0, mask)
}
fn format_word(level: u32, mask: u8) -> u32 {
    let data = level << 3 | mask as u32;
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ ((rem >> 9) * 0x537);
    }
    (data << 10 | rem) ^ 0x5412
}

/// 18-bit version word: BCH(18,6) with 0x1F25.
fn version_bits(ver: usize) -> u32 {
    let mut rem = ver as u32;
    for _ in 0..12 {
        rem = (rem << 1) ^ ((rem >> 11) * 0x1F25);
    }
    (ver as u32) << 12 | rem
}

/// Splits the data into blocks, appends each block's EC and interleaves them.
fn add_ecc_and_interleave(data: &[u8], ver: usize) -> Vec<u8> {
    let (nb, ecc) = (BLOCKS[ver - 1], ECC_PER_BLOCK[ver - 1]);
    let raw = raw_modules(ver) / 8;
    let short_n = nb - raw % nb;
    let short_len = raw / nb;
    let div = rs_divisor(ecc);
    let mut blocks: Vec<Vec<u8>> = Vec::with_capacity(nb);
    let mut k = 0;
    for i in 0..nb {
        let len = short_len - ecc + usize::from(i >= short_n);
        let mut b = data[k..k + len].to_vec();
        k += len;
        let e = rs_remainder(&b, &div);
        if i < short_n {
            b.push(0); // placeholder so all blocks line up; skipped below
        }
        b.extend(e);
        blocks.push(b);
    }
    let mut out = Vec::with_capacity(raw);
    for i in 0..=short_len {
        for (j, b) in blocks.iter().enumerate() {
            if i != short_len - ecc || j >= short_n {
                out.push(b[i]);
            }
        }
    }
    out
}

/// GF(256) product, polynomial 0x11D.
fn gf_mul(x: u8, y: u8) -> u8 {
    let mut z: u32 = 0;
    for i in (0..8).rev() {
        z = (z << 1) ^ ((z >> 7) * 0x11D);
        z ^= ((y as u32 >> i) & 1) * x as u32;
    }
    z as u8
}

/// Generator polynomial (x - α^0)(x - α^1)...(x - α^(degree-1)), leading 1 dropped.
fn rs_divisor(degree: usize) -> Vec<u8> {
    let mut r = vec![0u8; degree];
    r[degree - 1] = 1;
    let mut root = 1u8;
    for _ in 0..degree {
        for j in 0..degree {
            r[j] = gf_mul(r[j], root);
            if j + 1 < degree {
                r[j] ^= r[j + 1];
            }
        }
        root = gf_mul(root, 2);
    }
    r
}

fn rs_remainder(data: &[u8], div: &[u8]) -> Vec<u8> {
    let mut r = vec![0u8; div.len()];
    for &b in data {
        let f = b ^ r[0];
        r.remove(0);
        r.push(0);
        for (x, &c) in r.iter_mut().zip(div) {
            *x ^= gf_mul(c, f);
        }
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    // ISO/IEC 18004 Annex I: "01234567" as 1-M; data and EC codewords of the worked example
    #[test]
    fn reed_solomon_iso_example() {
        let data = [0x10, 0x20, 0x0C, 0x56, 0x61, 0x80, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11, 0xEC, 0x11];
        assert_eq!(rs_remainder(&data, &rs_divisor(10)), [0xA5, 0x24, 0xD4, 0xC1, 0xED, 0x36, 0xC7, 0x87, 0x2C, 0x55]);
    }

    /// Evaluates a codeword (highest degree first) at α^i: zero for every i < ecc when it is valid.
    fn syndromes_zero(cw: &[u8], ecc: usize) -> bool {
        let mut a = 1u8;
        (0..ecc).all(|_| {
            let s = cw.iter().fold(0u8, |acc, &c| gf_mul(acc, a) ^ c);
            a = gf_mul(a, 2);
            s == 0
        })
    }

    #[test]
    fn format_and_version_words() {
        assert_eq!(format_bits(0), 0b101010000010010); // M, mask 0
        assert_eq!(format_word(1, 0), 0b111011111000100); // L, mask 0
        assert_eq!(version_bits(7), 0x07C94);
        // ISO/IEC 18004 Annex E
        let table: [&[usize]; 10] = [&[], &[6, 18], &[6, 22], &[6, 26], &[6, 30], &[6, 34], &[6, 22, 38], &[6, 24, 42], &[6, 26, 46], &[6, 28, 50]];
        assert!((1..=10).all(|v| align_positions(v) == table[v - 1]));
        assert_eq!((1..=10).map(data_codewords).collect::<Vec<_>>(), [16, 28, 44, 64, 86, 108, 124, 154, 182, 216]);
    }

    /// Reads the symbol back the way a scanner does: format word, unmask, zigzag, de-interleave,
    /// check every block's Reed-Solomon syndromes, parse byte mode.
    fn decode(q: &Qr) -> String {
        let n = q.size;
        let ver = (n - 17) / 4;
        let fmt = (0..6).map(|i| (q.get(8, i) as u32) << i).sum::<u32>() | (q.get(8, 7) as u32) << 6 | (q.get(8, 8) as u32) << 7 | (q.get(7, 8) as u32) << 8 | (9..15).map(|i| (q.get(14 - i, 8) as u32) << i).sum::<u32>();
        let mask = (0..8u8).find(|&m| format_bits(m) == fmt).expect("format word of level M");
        let second = (0..8).map(|i| (q.get(n - 1 - i, 8) as u32) << i).sum::<u32>() | (8..15).map(|i| (q.get(8, n - 15 + i) as u32) << i).sum::<u32>();
        assert_eq!(fmt, second, "both format copies agree");
        let mut plain = Qr { size: n, dark: q.dark.clone() };
        let mut func = vec![false; n * n];
        let mut scratch = Qr { size: n, dark: vec![false; n * n] };
        scratch.draw_function_patterns(ver, &mut func);
        plain.apply_mask(mask, &func);
        // zigzag read
        let raw = raw_modules(ver) / 8;
        let mut cw = vec![0u8; raw];
        let mut i = 0;
        let mut right = n as i32 - 1;
        while right >= 1 {
            if right == 6 {
                right = 5;
            }
            for vert in 0..n {
                for j in 0..2 {
                    let x = (right - j) as usize;
                    let y = if (right + 1) & 2 == 0 { n - 1 - vert } else { vert };
                    if !func[y * n + x] && i < raw * 8 {
                        cw[i >> 3] |= (plain.get(x, y) as u8) << (7 - (i & 7));
                        i += 1;
                    }
                }
            }
            right -= 2;
        }
        // de-interleave
        let (nb, ecc) = (BLOCKS[ver - 1], ECC_PER_BLOCK[ver - 1]);
        let (short_n, short_len) = (nb - raw % nb, raw / nb);
        let mut blocks: Vec<Vec<u8>> = (0..nb).map(|_| Vec::new()).collect();
        let mut k = 0;
        for i in 0..=short_len {
            for (j, b) in blocks.iter_mut().enumerate() {
                if i != short_len - ecc || j >= short_n {
                    b.push(cw[k]);
                    k += 1;
                }
            }
        }
        let mut data = Vec::new();
        for b in &blocks {
            assert!(syndromes_zero(b, ecc), "block passes Reed-Solomon");
            data.extend_from_slice(&b[..b.len() - ecc]);
        }
        assert_eq!(data[0] >> 4, 4, "byte mode");
        let bit = |i: usize| (data[i >> 3] >> (7 - (i & 7))) & 1;
        let read = |from: usize, len: usize| (from..from + len).fold(0usize, |a, i| a << 1 | bit(i) as usize);
        let cb = count_bits(ver);
        let len = read(4, cb);
        (0..len).map(|c| read(4 + cb + c * 8, 8) as u8 as char).collect()
    }

    #[test]
    fn symbols_read_back() {
        for text in ["a", "http://192.168.1.20:8880/remote?key=0123456789abcdef0123456789abcdef", &"x".repeat(150), &"y".repeat(213)] {
            let q = Qr::encode(text).unwrap();
            // finder corners, timing, dark module
            assert!(q.get(0, 0) && q.get(6, 6) && !q.get(7, 7) && q.get(q.size - 1, 0) && q.get(0, q.size - 1));
            assert!((8..q.size - 8).all(|i| q.get(i, 6) == (i % 2 == 0)));
            assert!(q.get(8, q.size - 8));
            assert_eq!(decode(&q), text);
        }
        assert_eq!(Qr::encode("http://192.168.1.20:8880/remote?key=0123456789abcdef0123456789abcdef").unwrap().size, 37); // 71 bytes: version 5
        assert!(Qr::encode(&"z".repeat(214)).is_none());
    }

    #[test]
    fn syndromes_of_generated_ecc() {
        let data: Vec<u8> = (0u8..43).collect();
        let mut cw = data.clone();
        cw.extend(rs_remainder(&data, &rs_divisor(24)));
        assert!(syndromes_zero(&cw, 24));
        cw[3] ^= 1;
        assert!(!syndromes_zero(&cw, 24));
    }
}
