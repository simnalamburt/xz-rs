use crate::buffer::{InBuf, OutBuf};
use crate::types::*;
use core::ptr::NonNull;
/// # Safety
/// `block.filters` must be valid for the decoder.
pub unsafe fn lzma_block_buffer_decode(
    block: &mut lzma_block,
    allocator: *const lzma_allocator,
    input: InBuf<'_>,
    in_pos: &mut size_t,
    out: OutBuf<'_>,
    out_pos: &mut size_t,
) -> lzma_ret {
    let (input, in_size) = (input.as_ptr(), input.len());
    let (out, out_size) = (out.as_mut_ptr(), out.len());
    if *in_pos > in_size || *out_pos > out_size {
        return LZMA_PROG_ERROR;
    }
    let mut block_decoder: lzma_next_coder = LZMA_NEXT_CODER_INIT;
    let mut ret: lzma_ret = lzma_block_decoder_init(
        ::core::ptr::addr_of_mut!(block_decoder),
        allocator,
        NonNull::from(&mut *block),
    );
    if ret == LZMA_OK {
        let in_start: size_t = *in_pos;
        let out_start: size_t = *out_pos;
        ret = block_decoder.code(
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
                if *in_pos == in_size {
                    ret = LZMA_DATA_ERROR;
                } else {
                    ret = LZMA_BUF_ERROR;
                }
            }
            *in_pos = in_start;
            *out_pos = out_start;
        }
    }
    lzma_next_end(::core::ptr::addr_of_mut!(block_decoder), allocator);
    ret
}
