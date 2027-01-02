use super::word_filter::{convert_words_le, word_filter};
use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// Whether `instr` is an ADRP that is converted: only addresses in the range +/-512 MiB
/// are. arm64.c in xz explains why.
#[inline(always)]
fn is_adrp(instr: u32) -> bool {
    // In the range, the four highest bits of the address are the same. Adding one to them
    // leaves the upper three at zero then.
    (instr & 0x9f000000 ^ 0x90000000) | (instr.wrapping_add(0x100000) & 0xe00000) == 0
}
/// `EN`: encode, that is, make the relative address absolute.
#[inline(always)]
fn add_pc<const EN: bool>(src: u32, pc: u32) -> u32 {
    if EN {
        src.wrapping_add(pc)
    } else {
        src.wrapping_sub(pc)
    }
}
#[inline(always)]
fn convert_bl<const EN: bool>(instr: u32, pc: u32) -> u32 {
    // All 26 bits of the address are converted.
    if instr >> 26 == 0x25 {
        0x94000000 | add_pc::<EN>(instr, pc >> 2) & 0x03ffffff
    } else {
        instr
    }
}
#[inline(always)]
fn convert_adrp<const EN: bool>(instr: u32, pc: u32) -> u32 {
    let src = instr >> 29 & 3 | instr >> 3 & 0x1ffffc;
    let dest = add_pc::<EN>(src, pc >> 12);
    if is_adrp(instr) {
        instr & 0x9000001f
            | (dest & 3) << 29
            | (dest & 0x3fffc) << 3
            | (dest & 0x20000).wrapping_neg() & 0xe00000
    } else {
        instr
    }
}
#[inline(always)]
fn arm64_words<const EN: bool>(now_pos: u32, buffer: &mut [u8]) -> size_t {
    let done = convert_words_le(now_pos, buffer, convert_bl::<EN>);
    // ADRP takes more work, so this looks first where one is.
    let mut pc = now_pos;
    for block in buffer.chunks_mut(64) {
        let words = block.as_chunks::<4>().0;
        let found = words.iter().fold(false, |found, word| {
            found | is_adrp(u32::from_le_bytes(*word))
        });
        if found {
            convert_words_le(pc, block, convert_adrp::<EN>);
        }
        pc = pc.wrapping_add(64);
    }
    done
}
word_filter!(arm64_code_impl, arm64_words);
pub(super) unsafe fn arm64_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    arm64_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn arm64_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        arm64_code as lzma_simple_filter_function,
        0,
        4,
        4,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_arm64_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    arm64_coder_init(next, allocator, filters, true)
}
pub unsafe fn lzma_bcj_arm64_encode(mut start_offset: u32, buf: *mut u8, size: size_t) -> size_t {
    start_offset = (start_offset & !3u32) as u32;
    if size == 0 {
        return 0;
    }
    arm64_code_impl(
        start_offset,
        true,
        core::slice::from_raw_parts_mut(buf, size),
    )
}
pub(crate) unsafe fn lzma_simple_arm64_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    arm64_coder_init(next, allocator, filters, false)
}
pub unsafe fn lzma_bcj_arm64_decode(mut start_offset: u32, buf: *mut u8, size: size_t) -> size_t {
    start_offset = (start_offset & !3u32) as u32;
    if size == 0 {
        return 0;
    }
    arm64_code_impl(
        start_offset,
        false,
        core::slice::from_raw_parts_mut(buf, size),
    )
}
