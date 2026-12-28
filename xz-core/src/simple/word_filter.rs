//! The filters whose instructions are 32-bit words at multiples of four. Every word is
//! converted on its own, so there is no branch in the loop, and LLVM turns it into
//! vector code. C tests one word at a time.

use crate::types::size_t;

/// Replaces every word with `convert(word, position)`.
#[inline(always)]
fn convert_all(
    mut position: u32,
    buffer: &mut [u8],
    load: impl Fn([u8; 4]) -> u32,
    store: impl Fn(u32) -> [u8; 4],
    convert: impl Fn(u32, u32) -> u32,
) -> size_t {
    let words = buffer.as_chunks_mut::<4>().0;
    for word in words.iter_mut() {
        *word = store(convert(load(*word), position));
        position = position.wrapping_add(4);
    }
    words.len() * 4
}

#[inline(always)]
pub(super) fn convert_words_le(
    position: u32,
    buffer: &mut [u8],
    convert: impl Fn(u32, u32) -> u32,
) -> size_t {
    convert_all(
        position,
        buffer,
        u32::from_le_bytes,
        u32::to_le_bytes,
        convert,
    )
}

#[inline(always)]
pub(super) fn convert_words_be(
    position: u32,
    buffer: &mut [u8],
    convert: impl Fn(u32, u32) -> u32,
) -> size_t {
    convert_all(
        position,
        buffer,
        u32::from_be_bytes,
        u32::to_be_bytes,
        convert,
    )
}

/// Defines a filter function that is compiled for AVX2 as well on x86.
macro_rules! word_filter {
    ($name:ident, $generic:ident) => {
        fn $name(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> crate::types::size_t {
            #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
            {
                #[target_feature(enable = "avx2")]
                fn avx2(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> crate::types::size_t {
                    if is_encoder {
                        $generic::<true>(now_pos, buffer)
                    } else {
                        $generic::<false>(now_pos, buffer)
                    }
                }
                if buffer.len() >= 32 && std::arch::is_x86_feature_detected!("avx2") {
                    // SAFETY: AVX2 is what the detection above tests for.
                    return unsafe { avx2(now_pos, is_encoder, buffer) };
                }
            }
            if is_encoder {
                $generic::<true>(now_pos, buffer)
            } else {
                $generic::<false>(now_pos, buffer)
            }
        }
    };
}
pub(super) use word_filter;
