use super::word_filter::{convert_words_be, word_filter};
use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// `EN`: encode, that is, make the relative address absolute.
#[inline(always)]
fn sparc_words<const EN: bool>(now_pos: u32, buffer: &mut [u8]) -> size_t {
    convert_words_be(now_pos, buffer, |instr, pc| {
        let src = instr << 2;
        let dest = if EN {
            src.wrapping_add(pc)
        } else {
            src.wrapping_sub(pc)
        } >> 2;
        // CALL with an address of 23 bits, sign-extended to 30
        let sign = (dest >> 22 & 1).wrapping_neg() << 22;
        if instr & 0xffc00000 == 0x40000000 || instr & 0xffc00000 == 0x7fc00000 {
            0x40000000 | sign & 0x3fffffff | dest & 0x3fffff
        } else {
            instr
        }
    })
}
word_filter!(sparc_code_impl, sparc_words);
unsafe fn sparc_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    sparc_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn sparc_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        sparc_code as lzma_simple_filter_function,
        0,
        4,
        4,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_sparc_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    sparc_coder_init(next, allocator, filters, true)
}
pub(crate) unsafe fn lzma_simple_sparc_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    sparc_coder_init(next, allocator, filters, false)
}
