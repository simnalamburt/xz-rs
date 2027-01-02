use super::word_filter::{convert_words_le, word_filter};
use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// `EN`: encode, that is, make the relative address absolute.
#[inline(always)]
fn arm_words<const EN: bool>(now_pos: u32, buffer: &mut [u8]) -> size_t {
    convert_words_le(now_pos, buffer, |instr, position| {
        // The address is relative to two instructions after this one.
        let pc = position.wrapping_add(8);
        let src = instr << 2;
        let dest = if EN {
            src.wrapping_add(pc)
        } else {
            src.wrapping_sub(pc)
        };
        // BL, always executed
        if instr >> 24 == 0xeb {
            0xeb000000 | (dest >> 2 & 0xffffff)
        } else {
            instr
        }
    })
}
word_filter!(arm_code_impl, arm_words);
unsafe fn arm_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    arm_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn arm_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        arm_code as lzma_simple_filter_function,
        0,
        4,
        4,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_arm_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    arm_coder_init(next, allocator, filters, true)
}
pub(crate) unsafe fn lzma_simple_arm_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    arm_coder_init(next, allocator, filters, false)
}
