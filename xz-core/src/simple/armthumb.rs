use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// The halfwords of a block that `has_call` tests.
const BLOCK: usize = 16;
/// Whether BL begins at one of the first `BLOCK` halfwords of `bytes`. There is no branch
/// in the loop, and LLVM turns it into vector code.
#[inline(always)]
fn has_call(bytes: &[u8; 2 * BLOCK + 2]) -> bool {
    // SAFETY: both arrays lie in `bytes`. With loads of single bytes, LLVM makes slow code.
    let (first, second) = unsafe {
        (
            bytes.as_ptr().cast::<[u16; BLOCK]>().read_unaligned(),
            bytes
                .as_ptr()
                .add(2)
                .cast::<[u16; BLOCK]>()
                .read_unaligned(),
        )
    };
    let mut found = 0;
    for (first, second) in first.iter().zip(&second) {
        // 0 when both halves are those of BL
        let other = (u16::from_le(*first) ^ 0xf000 | u16::from_le(*second) ^ 0xf800) & 0xf800;
        found |= u16::from(other == 0);
    }
    found != 0
}
fn armthumb_code_impl(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> size_t {
    let mut i = 0;
    // Where the search for the next BL has to begin again
    let mut next_test = 0;
    loop {
        while i >= next_test
            && let Some(block) = buffer[i..].first_chunk()
        {
            next_test = i + 2 * BLOCK;
            if has_call(block) {
                break;
            }
            i = next_test;
        }
        let Some(pair) = buffer[i..].first_chunk_mut::<4>() else {
            return i as size_t;
        };
        // Test single bytes. When the application gives one byte at a time, a load of all
        // four would have to wait until they are in the cache.
        if pair[1] & 0xf8 == 0xf0 && pair[3] & 0xf8 == 0xf8 {
            let instr = u32::from_le_bytes(*pair);
            let src = ((instr & 0x7ff) << 11 | instr >> 16 & 0x7ff) << 1;
            let pc = now_pos.wrapping_add(i as u32).wrapping_add(4);
            let dest = if is_encoder {
                src.wrapping_add(pc)
            } else {
                src.wrapping_sub(pc)
            } >> 1;
            let instr = 0xf800f000 | (dest & 0x7ff) << 16 | dest >> 11 & 0x7ff;
            *pair = instr.to_le_bytes();
            i += 2;
        }
        i += 2;
    }
}
pub(super) unsafe fn armthumb_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    armthumb_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn armthumb_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        armthumb_code as lzma_simple_filter_function,
        0,
        4,
        2,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_armthumb_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    armthumb_coder_init(next, allocator, filters, true)
}
pub(crate) unsafe fn lzma_simple_armthumb_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    armthumb_coder_init(next, allocator, filters, false)
}
