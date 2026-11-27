//! Litematica's packed palette-index array.
//!
//! Entries use `bits_for_palette(len)` bits each and are packed tightly into
//! 64-bit words; unlike vanilla chunk storage an entry may span two words.

/// Bits per entry for a palette of `len` states (Litematica: at least 2).
pub fn bits_for_palette(len: usize) -> u32 {
    (usize::BITS - len.saturating_sub(1).leading_zeros()).max(2)
}

pub fn word_count(entries: usize, bits: u32) -> usize {
    (entries * bits as usize).div_ceil(64)
}

/// Unpack `entries` values. Returns None if `words` has the wrong length.
pub fn unpack(words: &[i64], entries: usize, bits: u32) -> Option<Vec<u32>> {
    if words.len() != word_count(entries, bits) || !(1..=32).contains(&bits) {
        return None;
    }
    let mask = (1u64 << bits) - 1;
    let mut out = Vec::with_capacity(entries);
    let mut bit: usize = 0;
    for _ in 0..entries {
        let w = bit >> 6;
        let sh = (bit & 63) as u32;
        let lo = (words[w] as u64) >> sh;
        let v = if sh + bits > 64 { lo | ((words[w + 1] as u64) << (64 - sh)) } else { lo };
        out.push((v & mask) as u32);
        bit += bits as usize;
    }
    Some(out)
}

/// Pack values (each must be `< 1 << bits`).
pub fn pack(values: &[u32], bits: u32) -> Vec<i64> {
    assert!((1..=32).contains(&bits));
    let mut words = vec![0u64; word_count(values.len(), bits)];
    let mut bit: usize = 0;
    for &v in values {
        debug_assert!(u64::from(v) < 1u64 << bits, "value {v} does not fit in {bits} bits");
        let v = u64::from(v);
        let w = bit >> 6;
        let sh = (bit & 63) as u32;
        words[w] |= v << sh;
        if sh + bits > 64 {
            words[w + 1] |= v >> (64 - sh);
        }
        bit += bits as usize;
    }
    words.into_iter().map(|w| w as i64).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bits_formula_matches_litematica() {
        assert_eq!(bits_for_palette(1), 2);
        assert_eq!(bits_for_palette(4), 2);
        assert_eq!(bits_for_palette(5), 3);
        assert_eq!(bits_for_palette(256), 8);
        assert_eq!(bits_for_palette(257), 9);
    }

    #[test]
    fn round_trip_with_spanning_entries() {
        for bits in [2, 3, 5, 7, 12, 13, 31] {
            let vals: Vec<u32> = (0..997u64).map(|i| ((i * 2_654_435_761) % (1 << bits)) as u32).collect();
            let packed = pack(&vals, bits);
            assert_eq!(packed.len(), word_count(vals.len(), bits));
            assert_eq!(unpack(&packed, vals.len(), bits).unwrap(), vals, "bits={bits}");
        }
    }

    #[test]
    fn wrong_length_is_rejected() {
        assert!(unpack(&[0; 3], 100, 5).is_none());
    }
}
