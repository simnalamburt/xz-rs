use crate::buffer::OutBuf;
use crate::common::filter_chain::FilterChain;
use crate::types::*;
use core::ptr::NonNull;
/// # Safety
/// `allocator` must be NULL or valid.
#[inline(always)]
pub unsafe fn lzma_raw_buffer_encode(
    filters: FilterChain<'_>,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: OutBuf<'_>,
    out_pos: &mut size_t,
) -> lzma_ret {
    raw_buffer_encode(
        filters,
        allocator,
        input,
        out.as_non_null(),
        out_pos,
        out.len(),
    )
}
/// [`lzma_raw_buffer_encode`] with the buffers taken apart, in C's order of
/// arguments, so that the wrapper in xz-sys leaves them where they are.
pub(crate) unsafe fn raw_buffer_encode(
    filters: FilterChain<'_>,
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
