use crate::common::filter_chain::CoderChain;
use crate::types::*;
fn ia64_code_impl(now_pos: u32, is_encoder: bool, buffer: &mut [u8]) -> size_t {
    // Which of the three slots of a bundle can hold a branch, by its template
    const BRANCH_TABLE: [u8; 32] = [
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 4, 4, 6, 6, 0, 0, 7, 7, 4, 4, 0, 0, 4, 4,
        0, 0,
    ];
    // An instruction is a branch when it has 0x5 in the four bits from 37 and 0 in the
    // three bits from 9. The slots start at the bits 5, 46 and 87 of the bundle, so the
    // bits of the second one are in both halves.
    const SLOT_0_MASK: u64 = 0xf << 42 | 0x7 << 14;
    const SLOT_0: u64 = 0x5 << 42;
    const SLOT_1_LOW_MASK: u64 = 0x7 << 55;
    const SLOT_1_HIGH_MASK: u64 = 0xf << 19;
    const SLOT_1_HIGH: u64 = 0x5 << 19;
    const SLOT_2_MASK: u64 = 0xf << 60 | 0x7 << 32;
    const SLOT_2: u64 = 0x5 << 60;
    const ADDRESS_MASK: u64 = 0x8fffff << 13;
    let bundles = buffer.as_chunks_mut::<16>().0;
    let mut position: u32 = now_pos;
    for bytes in bundles.iter_mut() {
        let mut bundle = u128::from_le_bytes(*bytes);
        let (low, high) = (bundle as u64, (bundle >> 64) as u64);
        let slot_0 = low & SLOT_0_MASK == SLOT_0;
        let slot_1 = high & SLOT_1_HIGH_MASK ^ SLOT_1_HIGH | low & SLOT_1_LOW_MASK == 0;
        let slot_2 = high & SLOT_2_MASK == SLOT_2;
        // Few bundles get past this, whatever the data. C looks at the template first.
        if !(slot_0 || slot_1 || slot_2) {
            position = position.wrapping_add(16);
            continue;
        }
        let mut branches = u8::from(slot_0) | u8::from(slot_1) << 1 | u8::from(slot_2) << 2;
        branches &= BRANCH_TABLE[low as usize & 0x1f];
        // The slots don't overlap: converting one doesn't change what was tested of another.
        while branches != 0 {
            let slot = branches.trailing_zeros();
            branches &= branches - 1;
            let shift: u32 = 5 + 41 * slot;
            let instr = (bundle >> shift) as u64;
            let src: u32 = ((instr >> 13 & 0xfffff) as u32 | ((instr >> 36 & 1) as u32) << 20) << 4;
            let dest: u32 = if is_encoder {
                src.wrapping_add(position)
            } else {
                src.wrapping_sub(position)
            } >> 4;
            let address = ((dest & 0xfffff) as u64) << 13 | ((dest & 0x100000) as u64) << 16;
            bundle &= !((ADDRESS_MASK as u128) << shift);
            bundle |= (address as u128) << shift;
            *bytes = bundle.to_le_bytes();
        }
        position = position.wrapping_add(16);
    }
    bundles.len() * 16
}
pub(super) unsafe fn ia64_code(
    _simple: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    ia64_code_impl(
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn ia64_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    lzma_simple_coder_init(
        next,
        allocator,
        filters,
        ia64_code as lzma_simple_filter_function,
        0,
        16,
        16,
        is_encoder,
    )
}
pub(crate) unsafe fn lzma_simple_ia64_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    ia64_coder_init(next, allocator, filters, true)
}
pub(crate) unsafe fn lzma_simple_ia64_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    ia64_coder_init(next, allocator, filters, false)
}
