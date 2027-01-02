use crate::types::*;
#[inline]
pub fn lzma_vli_size(vli: lzma_vli) -> u32 {
    if vli > LZMA_VLI_MAX {
        return 0;
    }
    // Seven bits per byte, and zero takes one byte too.
    let bits = lzma_vli::BITS - (vli | 1).leading_zeros();
    // This is bits.div_ceil(7) for the values that `bits` can have.
    ((bits + 6) * 37) >> 8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_changes_at_multiples_of_seven_bits() {
        assert_eq!(lzma_vli_size(0), 1);
        for bytes in 1..=LZMA_VLI_BYTES_MAX {
            let first_longer: lzma_vli = 1 << (7 * bytes);
            assert_eq!(lzma_vli_size(first_longer - 1), bytes);
            let longer = if bytes == LZMA_VLI_BYTES_MAX {
                0
            } else {
                bytes + 1
            };
            assert_eq!(lzma_vli_size(first_longer), longer);
        }
        assert_eq!(lzma_vli_size(LZMA_VLI_UNKNOWN), 0);
    }
}
