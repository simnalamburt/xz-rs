use super::word_filter::{convert_words_be, word_filter};
use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// `EN`: encode, that is, make the relative address absolute.
#[inline(always)]
fn powerpc_words<const EN: bool>(now_pos: u32, buffer: &mut [u8]) -> size_t {
    convert_words_be(now_pos, buffer, |instr, pc| {
        let src = instr & 0x03fffffc;
        let dest = if EN {
            src.wrapping_add(pc)
        } else {
            src.wrapping_sub(pc)
        };
        // B with the link bit and without the absolute bit
        if instr & 0xfc000003 == 0x48000001 {
            0x48000001 | dest & 0x03ffffff
        } else {
            instr
        }
    })
}
word_filter!(powerpc_code_impl, powerpc_words);
unsafe fn powerpc_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    powerpc_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn powerpc_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        powerpc_code as lzma_simple_filter_function,
        0,
        4,
        4,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_powerpc_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    powerpc_coder_init(next, allocator, filters, true)
}
pub(crate) unsafe fn lzma_simple_powerpc_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    powerpc_coder_init(next, allocator, filters, false)
}
