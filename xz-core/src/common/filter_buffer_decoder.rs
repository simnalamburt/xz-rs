use crate::buffer::{InBuf, OutBuf};
use crate::common::filter_chain::FilterChain;
use crate::types::*;
/// # Safety
/// `allocator` must be NULL or valid.
#[inline(always)]
pub unsafe fn lzma_raw_buffer_decode(
    filters: FilterChain<'_>,
    allocator: *const lzma_allocator,
    input: InBuf<'_>,
    in_pos: &mut size_t,
    out: OutBuf<'_>,
    out_pos: &mut size_t,
) -> lzma_ret {
    raw_buffer_decode(
        filters,
        allocator,
        input.as_ptr(),
        in_pos,
        input.len(),
        out.as_mut_ptr(),
        out_pos,
        out.len(),
    )
}
/// [`lzma_raw_buffer_decode`] with the buffers taken apart, in C's order of
/// arguments, so that the wrapper in xz-sys leaves them where they are.
pub(crate) unsafe fn raw_buffer_decode(
    filters: FilterChain<'_>,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    if *in_pos > in_size || *out_pos > out_size {
        return LZMA_PROG_ERROR;
    }
    let mut next: lzma_next_coder = LZMA_NEXT_CODER_INIT;
    let ret: lzma_ret = lzma_raw_decoder_init(::core::ptr::addr_of_mut!(next), allocator, filters);
    if ret != LZMA_OK {
        return ret;
    }
    let in_start: size_t = *in_pos;
    let out_start: size_t = *out_pos;
    let mut ret: lzma_ret = next.code(
        allocator,
        input,
        in_pos,
        in_size,
        out,
        out_pos,
        out_size,
        LZMA_FINISH,
    );
    if ret == LZMA_STREAM_END {
        ret = LZMA_OK;
    } else {
        if ret == LZMA_OK {
            if *in_pos != in_size {
                ret = LZMA_BUF_ERROR;
            } else if *out_pos != out_size {
                ret = LZMA_DATA_ERROR;
            } else {
                let mut tmp: [u8; 1] = [0; 1];
                let mut tmp_pos: size_t = 0;
                next.code(
                    allocator,
                    input,
                    in_pos,
                    in_size,
                    ::core::ptr::addr_of_mut!(tmp) as *mut u8,
                    ::core::ptr::addr_of_mut!(tmp_pos),
                    1,
                    LZMA_FINISH,
                );
                if tmp_pos == 1 {
                    ret = LZMA_BUF_ERROR;
                } else {
                    ret = LZMA_DATA_ERROR;
                }
            }
        }
        *in_pos = in_start;
        *out_pos = out_start;
    }
    lzma_next_end(::core::ptr::addr_of_mut!(next), allocator);
    ret
}
