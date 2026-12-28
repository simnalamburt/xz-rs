use crate::common::filter_chain::CoderChain;
use crate::types::*;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_simple_x86 {
    pub prev_mask: u32,
}
#[inline(always)]
fn is_call_or_jmp(b: u8) -> bool {
    b & 0xfe == 0xe8
}
/// Returns the position of the next CALL or JMP at or after `i`, or a number that is
/// at least `size` if there is none before `size`.
///
/// # Safety
/// `size + 4` bytes must be readable at `ptr`.
#[inline(always)]
unsafe fn find_call_or_jmp(ptr: *const u8, mut i: size_t, size: size_t) -> size_t {
    const ONES: u64 = u64::from_ne_bytes([0x01; 8]);
    const HIGHS: u64 = u64::from_ne_bytes([0x80; 8]);
    while i + 4 <= size {
        let bytes = u64::from_le(ptr.add(i).cast::<u64>().read_unaligned());
        // A byte of it is zero where is_call_or_jmp is true. Only the lowest zero byte
        // is found reliably, which is the one that is needed.
        let zero = bytes & !ONES ^ u64::from_ne_bytes([0xe8; 8]);
        let found = zero.wrapping_sub(ONES) & !zero & HIGHS;
        if found != 0 {
            return i + (found.trailing_zeros() / 8) as size_t;
        }
        i += 8;
    }
    while i < size && !is_call_or_jmp(*ptr.add(i)) {
        i += 1;
    }
    i
}
/// Tests if the lowest 8 bits of `b` are 0x00 or 0xFF.
#[inline(always)]
fn test_msbyte(b: u32) -> bool {
    b.wrapping_add(1) & 0xfe == 0
}
/// Converts the displacement of CALL (0xE8) and JMP (0xE9) when it is in the range
/// +/-16 MiB, that is, when its most significant byte is 0x00 or 0xFF.
///
/// If that byte is something else, the conversion is skipped, and a later
/// conversion that covers the byte must not turn it into 0x00 or 0xFF, or the
/// decoder would convert what the encoder skipped. The lowest three bits of
/// `prev_mask` say which of the previous three bytes were such a skipped 0xE8 or
/// 0xE9. One protected byte can be kept from becoming 0x00 or 0xFF if it isn't
/// one already. In all other cases the conversion is skipped as well.
///
/// x86.c in xz explains this in more detail.
fn x86_code_impl(
    simple: &mut lzma_simple_x86,
    now_pos: u32,
    is_encoder: bool,
    buffer: &mut [u8],
) -> size_t {
    if buffer.len() <= 4 {
        return 0;
    }
    let size: size_t = buffer.len() - 4;
    let ptr = buffer.as_mut_ptr();
    // The displacement is relative to the next instruction.
    let now_pos: u32 = now_pos.wrapping_add(5);
    // It is only updated when it is needed: this is the value for prev_pos.
    let mut prev_mask: u32 = simple.prev_mask;
    let mut prev_pos: size_t = 0;
    let mut i: size_t = 0;
    loop {
        // SAFETY: size is four less than the length of the buffer.
        i = unsafe { find_call_or_jmp(ptr, i, size) };
        if i >= size {
            // The search may have looked past the last position to filter.
            i = size;
            break;
        }
        let distance: size_t = i - prev_pos;
        prev_mask = if distance > 3 {
            0
        } else {
            prev_mask >> distance
        };
        prev_pos = i;
        // SAFETY: i < size, so the five bytes from i are in the buffer.
        let addr = unsafe { &mut *ptr.add(i + 1).cast::<[u8; 4]>() };
        if test_msbyte(addr[3] as u32)
            && (prev_mask == 0
                || prev_mask <= 4
                    && prev_mask != 3
                    && !test_msbyte(addr[(prev_mask >> 1) as usize] as u32))
        {
            let mut pc: u32 = now_pos.wrapping_add(i as u32);
            if !is_encoder {
                pc = pc.wrapping_neg();
            }
            let mut dest: u32 = u32::from_le_bytes(*addr).wrapping_add(pc);
            if prev_mask != 0 {
                let shift: u32 = (prev_mask & 6) << 2;
                if test_msbyte(dest >> shift) {
                    dest ^= (0x100u32 << shift).wrapping_sub(1);
                    dest = dest.wrapping_add(pc);
                    debug_assert!(!test_msbyte(dest >> shift));
                }
            }
            dest &= 0x01ffffff;
            dest |= (dest & 0x01000000).wrapping_neg();
            *addr = dest.to_le_bytes();
            i += 5;
        } else {
            prev_mask |= 1 << 3;
            i += 1;
        }
        // After a conversion, i can be up to four more than size.
        if i >= size {
            break;
        }
    }
    let distance: size_t = i - prev_pos;
    simple.prev_mask = if distance > 3 {
        0
    } else {
        prev_mask >> distance
    };
    i
}
unsafe fn x86_code(
    simple_ptr: *mut c_void,
    now_pos: u32,
    is_encoder: bool,
    buffer: *mut u8,
    size: size_t,
) -> size_t {
    if size == 0 {
        return 0;
    }
    x86_code_impl(
        &mut *(simple_ptr as *mut lzma_simple_x86),
        now_pos,
        is_encoder,
        core::slice::from_raw_parts_mut(buffer, size),
    )
}
unsafe fn x86_coder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    is_encoder: bool,
) -> lzma_ret {
    let ret: lzma_ret = lzma_simple_coder_init(
        next,
        allocator,
        filters,
        x86_code as lzma_simple_filter_function,
        core::mem::size_of::<lzma_simple_x86>(),
        5,
        1,
        is_encoder,
    );
    if ret == LZMA_OK {
        let coder: *mut lzma_simple_coder = (*next).coder_as::<lzma_simple_coder>();
        let simple: *mut lzma_simple_x86 = (*coder).simple as *mut lzma_simple_x86;
        (*simple).prev_mask = 0;
    }
    ret
}
pub(crate) unsafe fn lzma_simple_x86_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    x86_coder_init(next, allocator, filters, true)
}
pub unsafe fn lzma_bcj_x86_encode(start_offset: u32, buf: *mut u8, size: size_t) -> size_t {
    let mut simple: lzma_simple_x86 = lzma_simple_x86 { prev_mask: 0 };
    if size == 0 {
        return 0;
    }
    x86_code_impl(
        &mut simple,
        start_offset,
        true,
        core::slice::from_raw_parts_mut(buf, size),
    )
}
pub(crate) unsafe fn lzma_simple_x86_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    x86_coder_init(next, allocator, filters, false)
}
pub unsafe fn lzma_bcj_x86_decode(start_offset: u32, buf: *mut u8, size: size_t) -> size_t {
    let mut simple: lzma_simple_x86 = lzma_simple_x86 { prev_mask: 0 };
    if size == 0 {
        return 0;
    }
    x86_code_impl(
        &mut simple,
        start_offset,
        false,
        core::slice::from_raw_parts_mut(buf, size),
    )
}
