/// Converts a complete RFC 1951 raw Deflate stream (ending with `BFINAL=1`) produced by `libdeflater`
/// into a byte-aligned, sync-flushed non-final block sequence (`BFINAL=0`, ending with `00 00 FF FF`).
///
/// Optimized with 64-bit word bit-refills, an 11-bit L1-resident Huffman lookup table, and
/// stack-allocated code-length buffers so scanning takes a tiny fraction of compression time.
pub fn make_non_final_sync(buf: &mut Vec<u8>) -> bool {
    let Some((last_header_bit, end_bit)) = find_final_block_positions(buf) else {
        return false;
    };

    // Clear BFINAL bit (LSB-first per RFC 1951 §3.1.1)
    let hdr_byte = last_header_bit >> 3;
    let hdr_shift = last_header_bit & 7;
    buf[hdr_byte] &= !(1u8 << hdr_shift);

    // Append empty non-final stored block: 3 bits `000` (BFINAL=0, BTYPE=00),
    // pad to byte boundary with zeros, then LEN=0x0000, NLEN=0xFFFF.
    let mut bit_pos = end_bit;
    let total_bytes_needed = (bit_pos + 3).div_ceil(8) + 4;
    if total_bytes_needed > buf.len() {
        buf.resize(total_bytes_needed, 0);
    }

    for _ in 0..3 {
        buf[bit_pos >> 3] &= !(1u8 << (bit_pos & 7));
        bit_pos += 1;
    }
    let byte_pos = bit_pos.div_ceil(8);
    if (bit_pos & 7) != 0 {
        let mask = (1u8 << (bit_pos & 7)) - 1;
        buf[byte_pos - 1] &= mask;
    }
    buf[byte_pos] = 0x00;
    buf[byte_pos + 1] = 0x00;
    buf[byte_pos + 2] = 0xFF;
    buf[byte_pos + 3] = 0xFF;
    buf.truncate(byte_pos + 4);
    true
}

const FAST_BITS: usize = 11;
const FAST_MASK: u64 = (1 << FAST_BITS) - 1;

/// Fast canonical Huffman decoder table (up to 15-bit codes per RFC 1951).
struct HuffTable {
    /// Packed as `(symbol << 4) | bit_len` (0 if length > FAST_BITS or invalid).
    fast: [u16; 1 << FAST_BITS],
    counts: [u16; 16],
    symbols: [u16; 288],
}

impl HuffTable {
    fn from_lengths(lengths: &[u8]) -> Option<Self> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return None;
            }
            if len > 0 {
                counts[len as usize] += 1;
            }
        }

        let mut offsets = [0u16; 16];
        let mut sum = 0u16;
        for bits in 1..=15 {
            offsets[bits] = sum;
            sum = sum.checked_add(counts[bits])?;
        }
        if sum as usize > 288 {
            return None;
        }

        let mut next_code = [0u32; 16];
        let mut code = 0u32;
        for bits in 1..=15 {
            code = (code + counts[bits - 1] as u32) << 1;
            next_code[bits] = code;
        }

        let mut symbols = [0u16; 288];
        let mut fast = [0u16; 1 << FAST_BITS];

        for (sym, &len) in lengths.iter().enumerate() {
            if len == 0 {
                continue;
            }
            let l = len as usize;
            let c = next_code[l];
            next_code[l] += 1;

            let idx = offsets[l] as usize;
            offsets[l] += 1;
            symbols[idx] = sym as u16;

            if l <= FAST_BITS {
                let rev = reverse_bits(c, len) as usize;
                let step = 1usize << l;
                let entry = ((sym as u16) << 4) | (len as u16);
                let mut k = rev;
                while k < fast.len() {
                    fast[k] = entry;
                    k += step;
                }
            }
        }

        Some(Self {
            fast,
            counts,
            symbols,
        })
    }

    #[inline(always)]
    fn decode(&self, br: &mut BitReader<'_>) -> Option<u16> {
        if br.count < 15 {
            br.refill();
        }
        let entry = self.fast[(br.bits & FAST_MASK) as usize];
        if entry != 0 {
            let len = (entry & 0x0F) as u32;
            if br.count >= len {
                br.bits >>= len;
                br.count -= len;
                return Some(entry >> 4);
            }
        }
        self.decode_slow(br)
    }

    #[cold]
    fn decode_slow(&self, br: &mut BitReader<'_>) -> Option<u16> {
        let mut code = 0u32;
        let mut first = 0u32;
        let mut index = 0usize;
        for len in 1..=15 {
            code |= br.read_bits(1)?;
            let count = self.counts[len] as u32;
            if code < first + count {
                return Some(self.symbols[index + (code - first) as usize]);
            }
            index += count as usize;
            first = (first + count) << 1;
            code <<= 1;
        }
        None
    }
}

#[inline(always)]
fn reverse_bits(mut code: u32, len: u8) -> u32 {
    code = code.reverse_bits();
    code >> (32 - len)
}

struct BitReader<'a> {
    data: &'a [u8],
    byte_pos: usize,
    bits: u64,
    count: u32,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self {
            data,
            byte_pos: 0,
            bits: 0,
            count: 0,
        }
    }

    #[inline(always)]
    fn bit_pos(&self) -> usize {
        self.byte_pos * 8 - self.count as usize
    }

    /// Fast 64-bit little-endian refill when at least 8 bytes remain in input.
    #[inline(always)]
    fn refill(&mut self) {
        if self.byte_pos + 8 <= self.data.len() {
            let word = u64::from_le_bytes(
                self.data[self.byte_pos..self.byte_pos + 8]
                    .try_into()
                    .unwrap(),
            );
            self.bits |= word << self.count;
            let bytes_added = (63 - self.count) >> 3;
            self.byte_pos += bytes_added as usize;
            self.count += bytes_added * 8;
        } else {
            while self.count <= 56 && self.byte_pos < self.data.len() {
                self.bits |= (self.data[self.byte_pos] as u64) << self.count;
                self.byte_pos += 1;
                self.count += 8;
            }
        }
    }

    #[inline(always)]
    fn read_bits(&mut self, n: u32) -> Option<u32> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return None;
            }
        }
        let val = (self.bits & ((1u64 << n) - 1)) as u32;
        self.bits >>= n;
        self.count -= n;
        Some(val)
    }

    #[inline(always)]
    fn skip_bits(&mut self, n: u32) -> Option<()> {
        if self.count < n {
            self.refill();
            if self.count < n {
                return None;
            }
        }
        self.bits >>= n;
        self.count -= n;
        Some(())
    }

    fn align_byte(&mut self) {
        let drop = self.count & 7;
        self.bits >>= drop;
        self.count -= drop;
    }

    fn skip_bytes(&mut self, len: usize) -> Option<()> {
        let cur = self.byte_pos - (self.count / 8) as usize;
        let next = cur.checked_add(len)?;
        if next > self.data.len() {
            return None;
        }
        self.byte_pos = next;
        self.bits = 0;
        self.count = 0;
        Some(())
    }
}

const LEN_EXTRA: [u8; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_EXTRA: [u8; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];
const CL_ORDER: [usize; 19] = [
    16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
];

fn find_final_block_positions(data: &[u8]) -> Option<(usize, usize)> {
    let mut br = BitReader::new(data);

    loop {
        let header_bit = br.bit_pos();
        let bfinal = br.read_bits(1)?;
        let btype = br.read_bits(2)?;

        match btype {
            0 => {
                br.align_byte();
                let len = br.read_bits(16)? as usize;
                let nlen = br.read_bits(16)? as usize;
                if (len ^ 0xFFFF) != nlen {
                    return None;
                }
                br.skip_bytes(len)?;
            }
            1 => {
                let mut lit_lens = [0u8; 288];
                lit_lens[0..144].fill(8);
                lit_lens[144..256].fill(9);
                lit_lens[256..280].fill(7);
                lit_lens[280..288].fill(8);
                let dist_lens = [5u8; 32];
                let lit_tbl = HuffTable::from_lengths(&lit_lens)?;
                let dist_tbl = HuffTable::from_lengths(&dist_lens)?;
                skip_huffman_symbols(&mut br, &lit_tbl, &dist_tbl)?;
            }
            2 => {
                let hlit = br.read_bits(5)? as usize + 257;
                let hdist = br.read_bits(5)? as usize + 1;
                let hclen = br.read_bits(4)? as usize + 4;
                if hlit > 286 || hdist > 30 {
                    return None;
                }

                let mut cl_lens = [0u8; 19];
                for &idx in &CL_ORDER[..hclen] {
                    cl_lens[idx] = br.read_bits(3)? as u8;
                }
                let cl_tbl = HuffTable::from_lengths(&cl_lens)?;

                let total = hlit + hdist;
                let mut all_lens = [0u8; 320];
                let mut i = 0;
                while i < total {
                    let sym = cl_tbl.decode(&mut br)? as usize;
                    match sym {
                        0..=15 => {
                            all_lens[i] = sym as u8;
                            i += 1;
                        }
                        16 => {
                            if i == 0 {
                                return None;
                            }
                            let repeat = br.read_bits(2)? as usize + 3;
                            let prev = all_lens[i - 1];
                            if i + repeat > total {
                                return None;
                            }
                            all_lens[i..i + repeat].fill(prev);
                            i += repeat;
                        }
                        17 => {
                            let repeat = br.read_bits(3)? as usize + 3;
                            if i + repeat > total {
                                return None;
                            }
                            i += repeat;
                        }
                        18 => {
                            let repeat = br.read_bits(7)? as usize + 11;
                            if i + repeat > total {
                                return None;
                            }
                            i += repeat;
                        }
                        _ => return None,
                    }
                }

                let lit_tbl = HuffTable::from_lengths(&all_lens[..hlit])?;
                let dist_tbl = HuffTable::from_lengths(&all_lens[hlit..total])?;
                skip_huffman_symbols(&mut br, &lit_tbl, &dist_tbl)?;
            }
            _ => return None,
        }

        if bfinal == 1 {
            return Some((header_bit, br.bit_pos()));
        }
    }
}

#[inline(always)]
fn skip_huffman_symbols(
    br: &mut BitReader<'_>,
    lit_tbl: &HuffTable,
    dist_tbl: &HuffTable,
) -> Option<()> {
    loop {
        let sym = lit_tbl.decode(br)? as usize;
        if sym < 256 {
            continue;
        }
        if sym == 256 {
            return Some(());
        }
        if sym > 285 {
            return None;
        }
        let le = LEN_EXTRA[sym - 257] as u32;
        if le > 0 {
            br.skip_bits(le)?;
        }
        let dsym = dist_tbl.decode(br)? as usize;
        if dsym > 29 {
            return None;
        }
        let de = DIST_EXTRA[dsym] as u32;
        if de > 0 {
            br.skip_bits(de)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Decompress, FlushDecompress};
    use libdeflater::{CompressionLvl, Compressor};

    #[test]
    fn concatenates_multiple_libdeflate_blocks_valid_for_zlib() {
        let mut comp = Compressor::new(CompressionLvl::new(6).unwrap());
        let chunk_a = b"FluxZip parallel libdeflate block A! ".repeat(5000);
        let chunk_b: Vec<u8> = (0..100_000u32).map(|i| ((i * 73) ^ (i >> 5)) as u8).collect();
        let chunk_c = "Final block C with åäöÅÄÖ UTF-8 text!".as_bytes().repeat(2000);

        let mut compress_one = |data: &[u8], is_final: bool| {
            let mut out = vec![0u8; comp.deflate_compress_bound(data.len())];
            let n = comp.deflate_compress(data, &mut out).unwrap();
            out.truncate(n);
            if !is_final {
                assert!(make_non_final_sync(&mut out));
            }
            out
        };

        let ba = compress_one(&chunk_a, false);
        let bb = compress_one(&chunk_b, false);
        let bc = compress_one(&chunk_c, true);

        let mut stream = Vec::new();
        stream.extend_from_slice(&ba);
        stream.extend_from_slice(&bb);
        stream.extend_from_slice(&bc);

        let mut expected = Vec::new();
        expected.extend_from_slice(&chunk_a);
        expected.extend_from_slice(&chunk_b);
        expected.extend_from_slice(&chunk_c);

        let mut dec = Decompress::new(false);
        let mut actual = Vec::with_capacity(expected.len());
        let st = dec
            .decompress_vec(&stream, &mut actual, FlushDecompress::Finish)
            .unwrap();
        assert_eq!(st, flate2::Status::StreamEnd);
        assert_eq!(actual, expected);
    }
}
