//! Minimal pure-Rust RFC 1950 (zlib) + RFC 1951 (DEFLATE) decompressor for loose Git objects.
//! Supports stored (type 0), fixed Huffman (type 1), and dynamic Huffman (type 2) blocks.
//! Zero `unsafe`, zero external dependencies.

const LEN_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

struct BitReader<'a> {
    data: &'a [u8],
    pos: usize,
    buf: u64,
    bits: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            pos: 0,
            buf: 0,
            bits: 0,
        }
    }

    fn fill(&mut self, need: u32) {
        while self.bits < need && self.pos < self.data.len() {
            self.buf |= u64::from(self.data[self.pos]) << self.bits;
            self.pos += 1;
            self.bits += 8;
        }
    }

    fn read_bits(&mut self, n: u32) -> Result<u32, String> {
        self.fill(n);
        if self.bits < n {
            return Err("unexpected EOF in deflate stream".into());
        }
        let mask = if n == 32 { u64::from(u32::MAX) } else { (1u64 << n) - 1 };
        let val = (self.buf & mask) as u32;
        self.buf >>= n;
        self.bits -= n;
        Ok(val)
    }

    fn align_byte(&mut self) {
        let drop_bits = self.bits % 8;
        self.buf >>= drop_bits;
        self.bits -= drop_bits;
    }

    fn read_u16_le(&mut self) -> Result<u16, String> {
        let lo = self.read_bits(8)? as u16;
        let hi = self.read_bits(8)? as u16;
        Ok(lo | (hi << 8))
    }
}

struct Huffman {
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn build(lengths: &[u8]) -> Result<Self, String> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len as usize > 15 {
                return Err("huffman code length exceeds 15".into());
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }
        let mut offsets = [0usize; 16];
        let mut sum = 0usize;
        for bits in 1..=15 {
            offsets[bits] = sum;
            sum += usize::from(counts[bits]);
        }
        let mut symbols = vec![0u16; sum];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                let idx = offsets[len as usize];
                symbols[idx] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Self { counts, symbols })
    }

    fn decode(&self, br: &mut BitReader<'_>) -> Result<u16, String> {
        let mut code = 0u32;
        let mut first = 0u32;
        let mut index = 0usize;
        for len in 1..=15 {
            code |= br.read_bits(1)?;
            let count = u32::from(self.counts[len]);
            if code < first + count {
                return Ok(self.symbols[index + (code - first) as usize]);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err("invalid huffman code in deflate stream".into())
    }
}

fn fixed_tables() -> Result<(Huffman, Huffman), String> {
    let mut litlen = [0u8; 288];
    for l in &mut litlen[0..144] {
        *l = 8;
    }
    for l in &mut litlen[144..256] {
        *l = 9;
    }
    for l in &mut litlen[256..280] {
        *l = 7;
    }
    for l in &mut litlen[280..288] {
        *l = 8;
    }
    let dist = [5u8; 32];
    Ok((Huffman::build(&litlen)?, Huffman::build(&dist)?))
}

fn dynamic_tables(br: &mut BitReader<'_>) -> Result<(Huffman, Huffman), String> {
    let hlit = br.read_bits(5)? as usize + 257;
    let hdist = br.read_bits(5)? as usize + 1;
    let hclen = br.read_bits(4)? as usize + 4;
    if hlit > 286 || hdist > 30 {
        return Err("invalid dynamic huffman table sizes".into());
    }
    let mut cl_lens = [0u8; 19];
    for i in 0..hclen {
        cl_lens[CL_ORDER[i]] = br.read_bits(3)? as u8;
    }
    let cl_tree = Huffman::build(&cl_lens)?;
    let total = hlit + hdist;
    let mut lens = Vec::with_capacity(total);
    while lens.len() < total {
        let sym = cl_tree.decode(br)?;
        match sym {
            0..=15 => lens.push(sym as u8),
            16 => {
                let repeat = br.read_bits(2)? as usize + 3;
                let prev = *lens.last().ok_or("repeat with no previous code length")?;
                for _ in 0..repeat {
                    lens.push(prev);
                }
            }
            17 => {
                let repeat = br.read_bits(3)? as usize + 3;
                lens.resize(lens.len() + repeat, 0);
            }
            18 => {
                let repeat = br.read_bits(7)? as usize + 11;
                lens.resize(lens.len() + repeat, 0);
            }
            _ => return Err("invalid code length symbol".into()),
        }
    }
    if lens.len() != total {
        return Err("huffman code length overflow".into());
    }
    Ok((Huffman::build(&lens[..hlit])?, Huffman::build(&lens[hlit..])?))
}

/// Decompress a zlib (RFC 1950) wrapped DEFLATE (RFC 1951) payload.
pub fn decompress_zlib(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.len() < 6 {
        return Err("zlib stream too short".into());
    }
    let cmf = input[0];
    let flg = input[1];
    if (cmf & 0x0f) != 8 {
        return Err("unsupported zlib compression method".into());
    }
    if (u16::from(cmf) * 256 + u16::from(flg)) % 31 != 0 {
        return Err("invalid zlib header checksum".into());
    }
    if (flg & 0x20) != 0 {
        return Err("preset zlib dictionaries are not supported".into());
    }
    let mut br = BitReader::new(&input[2..input.len() - 4]);
    let mut out = Vec::new();
    loop {
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;
        match btype {
            0 => {
                br.align_byte();
                let len = br.read_u16_le()?;
                let nlen = br.read_u16_le()?;
                if len != !nlen {
                    return Err("stored block length mismatch".into());
                }
                for _ in 0..len {
                    out.push(br.read_bits(8)? as u8);
                }
            }
            1 | 2 => {
                let (litlen, dist) = if btype == 1 {
                    fixed_tables()?
                } else {
                    dynamic_tables(&mut br)?
                };
                loop {
                    let sym = litlen.decode(&mut br)?;
                    if sym < 256 {
                        out.push(sym as u8);
                    } else if sym == 256 {
                        break;
                    } else {
                        let li = (sym - 257) as usize;
                        if li >= LEN_BASE.len() {
                            return Err("invalid length symbol".into());
                        }
                        let length = usize::from(LEN_BASE[li])
                            + br.read_bits(u32::from(LEN_EXTRA[li]))? as usize;
                        let di = dist.decode(&mut br)? as usize;
                        if di >= DIST_BASE.len() {
                            return Err("invalid distance symbol".into());
                        }
                        let distance = usize::from(DIST_BASE[di])
                            + br.read_bits(u32::from(DIST_EXTRA[di]))? as usize;
                        if distance == 0 || distance > out.len() {
                            return Err("invalid back-reference distance".into());
                        }
                        for _ in 0..length {
                            let b = out[out.len() - distance];
                            out.push(b);
                        }
                    }
                }
            }
            _ => return Err("reserved deflate block type".into()),
        }
        if bfinal != 0 {
            break;
        }
    }
    Ok(out)
}
