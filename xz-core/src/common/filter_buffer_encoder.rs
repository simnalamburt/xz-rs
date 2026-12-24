use crate::types::*;
use core::ptr::NonNull;
/// # Safety
/// `filters` must be NULL or a chain that `LZMA_VLI_UNKNOWN` ends, and `out`
/// writable from `*out_pos` up to `out_size`.
pub unsafe fn lzma_raw_buffer_encode(
    filters: *const lzma_filter,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: NonNull<u8>,
    out_pos: &mut size_t,
    out_size: size_t,
) -> lzma_ret {
    if *out_pos > out_size {
        return LZMA_PROG_ERROR;
    }
    let mut next: lzma_next_coder = LZMA_NEXT_CODER_INIT;
    let ret: lzma_ret = lzma_raw_encoder_init(::core::ptr::addr_of_mut!(next), allocator, filters);
    if ret != LZMA_OK {
        return ret;
    }
    let out_start: size_t = *out_pos;
    let mut in_pos: size_t = 0;
    let mut ret: lzma_ret = next.code(
        allocator,
        input.as_ptr(),
        ::core::ptr::addr_of_mut!(in_pos),
        input.len(),
        out.as_ptr(),
        out_pos,
        out_size,
        LZMA_FINISH,
    );
    lzma_next_end(::core::ptr::addr_of_mut!(next), allocator);
    if ret == LZMA_STREAM_END {
        ret = LZMA_OK;
    } else {
        if ret == LZMA_OK {
            ret = LZMA_BUF_ERROR;
        }
        *out_pos = out_start;
    }
    ret
}
