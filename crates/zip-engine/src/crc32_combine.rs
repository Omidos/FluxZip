/// Combines two CRC-32 checksums (`crc1` of first segment, `crc2` of second segment of length `len2`)
/// into the CRC-32 of their concatenation, in O(log(len2)) time without re-reading data.
/// Uses the standard IEEE 802.3 polynomial (0xEDB88320) identical to zlib's `crc32_combine`.
pub fn crc32_combine(mut crc1: u32, crc2: u32, mut len2: u64) -> u32 {
    if len2 == 0 {
        return crc1;
    }

    let mut odd = [0u32; 32];
    let mut even = [0u32; 32];

    // Put operator for one zero bit in `odd`
    odd[0] = 0xEDB8_8320;
    let mut row = 1u32;
    for slot in &mut odd[1..] {
        *slot = row;
        row <<= 1;
    }

    // Put operator for two zero bits in `even`
    gf2_matrix_square(&mut even, &odd);
    // Put operator for four zero bits in `odd`
    gf2_matrix_square(&mut odd, &even);

    loop {
        gf2_matrix_square(&mut even, &odd);
        if (len2 & 1) != 0 {
            crc1 = gf2_matrix_times(&even, crc1);
        }
        len2 >>= 1;
        if len2 == 0 {
            break;
        }

        gf2_matrix_square(&mut odd, &even);
        if (len2 & 1) != 0 {
            crc1 = gf2_matrix_times(&odd, crc1);
        }
        len2 >>= 1;
        if len2 == 0 {
            break;
        }
    }

    crc1 ^ crc2
}

fn gf2_matrix_times(mat: &[u32; 32], mut vec: u32) -> u32 {
    let mut sum = 0u32;
    let mut i = 0;
    while vec != 0 {
        if (vec & 1) != 0 {
            sum ^= mat[i];
        }
        vec >>= 1;
        i += 1;
    }
    sum
}

fn gf2_matrix_square(square: &mut [u32; 32], mat: &[u32; 32]) {
    for (s, &m) in square.iter_mut().zip(mat.iter()) {
        *s = gf2_matrix_times(mat, m);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn combine_matches_single_pass_crc32() {
        let a = b"Hello, parallel world! ";
        let b = b"FluxZip combines block CRCs without re-reading input.";
        let mut combined = Vec::new();
        combined.extend_from_slice(a);
        combined.extend_from_slice(b);

        let expected = crc32fast::hash(&combined);
        let c1 = crc32fast::hash(a);
        let c2 = crc32fast::hash(b);
        assert_eq!(crc32_combine(c1, c2, b.len() as u64), expected);
    }
}
