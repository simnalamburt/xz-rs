use crate::common::filter_chain::FilterChain;
use crate::types::*;
use core::ptr::NonNull;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_block_coder {
    pub next: lzma_next_coder,
    pub block: *mut lzma_block,
    pub sequence: block_encoder_seq,
    pub compressed_size: lzma_vli,
    pub uncompressed_size: lzma_vli,
    pub pos: size_t,
    pub check: lzma_check_state,
}
pub type block_encoder_seq = c_uint;
pub const SEQ_CHECK: block_encoder_seq = 2;
pub const SEQ_PADDING: block_encoder_seq = 1;
pub const SEQ_CODE: block_encoder_seq = 0;
unsafe fn block_encode(
    coder: &mut lzma_block_coder,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    action: lzma_action,
) -> lzma_ret {
    if (LZMA_VLI_MAX).wrapping_sub(coder.uncompressed_size)
        < in_size.wrapping_sub(*in_pos) as lzma_vli
    {
        return LZMA_DATA_ERROR;
    }
    match coder.sequence {
        0 => {
            let in_start: size_t = *in_pos;
            let out_start: size_t = *out_pos;
            let ret: lzma_ret = coder.next.code(
                allocator, input, in_pos, in_size, out, out_pos, out_size, action,
            );
            let in_used: size_t = *in_pos - in_start;
            let out_used: size_t = *out_pos - out_start;
            if (COMPRESSED_SIZE_MAX).wrapping_sub(coder.compressed_size) < out_used as lzma_vli {
                return LZMA_DATA_ERROR;
            }
            coder.compressed_size += out_used as lzma_vli;
            coder.uncompressed_size += in_used as lzma_vli;
            if in_used > 0 {
                lzma_check_update(
                    ::core::ptr::addr_of_mut!(coder.check),
                    (*coder.block).check,
                    input.add(in_start),
                    in_used,
                );
            }
            if ret != LZMA_STREAM_END || action == LZMA_SYNC_FLUSH {
                return ret;
            }
            (*coder.block).compressed_size = coder.compressed_size;
            (*coder.block).uncompressed_size = coder.uncompressed_size;
            coder.sequence = SEQ_PADDING;
        }
        1 | 2 => {}
        _ => return LZMA_PROG_ERROR,
    }
    if coder.sequence != SEQ_CHECK {
        while coder.compressed_size & 3 != 0 {
            if *out_pos >= out_size {
                return LZMA_OK;
            }
            *out.add(*out_pos) = 0;
            *out_pos += 1;
            coder.compressed_size += 1;
        }
        if (*coder.block).check == LZMA_CHECK_NONE {
            return LZMA_STREAM_END;
        }
        lzma_check_finish(::core::ptr::addr_of_mut!(coder.check), (*coder.block).check);
        coder.sequence = SEQ_CHECK;
    }
    let check_size: size_t = lzma_check_size((*coder.block).check) as size_t;
    lzma_bufcpy(
        ::core::ptr::addr_of_mut!(coder.check.buffer.u8_0) as *mut u8,
        ::core::ptr::addr_of_mut!(coder.pos),
        check_size,
        out,
        out_pos,
        out_size,
    );
    if coder.pos < check_size {
        return LZMA_OK;
    }
    core::ptr::copy_nonoverlapping(
        ::core::ptr::addr_of_mut!(coder.check.buffer.u8_0) as *const u8,
        ::core::ptr::addr_of_mut!((*coder.block).raw_check) as *mut u8,
        check_size,
    );
    LZMA_STREAM_END
}
unsafe fn block_encoder_end(coder: &mut lzma_block_coder, allocator: *const lzma_allocator) {
    lzma_next_end(::core::ptr::addr_of_mut!(coder.next), allocator);
}
unsafe fn block_encoder_update(
    coder: &mut lzma_block_coder,
    allocator: *const lzma_allocator,
    _filters: FilterChain<'_>,
    reversed_filters: FilterChain<'_>,
) -> lzma_ret {
    if coder.sequence != SEQ_CODE {
        return LZMA_PROG_ERROR;
    }
    lzma_next_filter_update(
        ::core::ptr::addr_of_mut!(coder.next),
        allocator,
        reversed_filters,
    )
}
pub(crate) unsafe fn lzma_block_encoder_init(
    next: *mut lzma_next_coder,
    allocator: *const lzma_allocator,
    block: NonNull<lzma_block>,
) -> lzma_ret {
    let block_ptr: *mut lzma_block = block.as_ptr();
    let block: &lzma_block = &*block_ptr;
    if core::mem::transmute::<
        Option<
            unsafe fn(*mut lzma_next_coder, *const lzma_allocator, NonNull<lzma_block>) -> lzma_ret,
        >,
        uintptr_t,
    >(Some(
        lzma_block_encoder_init
            as unsafe fn(
                *mut lzma_next_coder,
                *const lzma_allocator,
                NonNull<lzma_block>,
            ) -> lzma_ret,
    )) != (*next).init
    {
        lzma_next_end(next, allocator);
    }
    (*next).init = core::mem::transmute::<
        Option<
            unsafe fn(*mut lzma_next_coder, *const lzma_allocator, NonNull<lzma_block>) -> lzma_ret,
        >,
        uintptr_t,
    >(Some(
        lzma_block_encoder_init
            as unsafe fn(
                *mut lzma_next_coder,
                *const lzma_allocator,
                NonNull<lzma_block>,
            ) -> lzma_ret,
    ));
    if block.version > 1 {
        return LZMA_OPTIONS_ERROR;
    }
    if block.check as c_uint > LZMA_CHECK_ID_MAX as c_uint {
        return LZMA_PROG_ERROR;
    }
    if lzma_check_is_supported(block.check) == 0 {
        return LZMA_UNSUPPORTED_CHECK;
    }
    let mut coder: *mut lzma_block_coder = (*next).coder_as::<lzma_block_coder>();
    if coder.is_null() {
        coder = crate::alloc::internal_alloc_object::<lzma_block_coder>(allocator);
        if coder.is_null() {
            return LZMA_MEM_ERROR;
        }
        (*next).set_coder(coder);
        (*coder).next = LZMA_NEXT_CODER_INIT;
    }
    (*coder).sequence = SEQ_CODE;
    (*coder).block = block_ptr;
    (*coder).compressed_size = 0;
    (*coder).uncompressed_size = 0;
    (*coder).pos = 0;
    lzma_check_init(::core::ptr::addr_of_mut!((*coder).check), block.check);
    let Some(filters) = FilterChain::from_nullable(block.filters) else {
        return LZMA_PROG_ERROR;
    };
    lzma_raw_encoder_init(::core::ptr::addr_of_mut!((*coder).next), allocator, filters)
}
impl NextCoder for lzma_block_coder {
    unsafe fn code(
        &mut self,
        allocator: *const lzma_allocator,
        input: *const u8,
        in_pos: *mut size_t,
        in_size: size_t,
        out: *mut u8,
        out_pos: *mut size_t,
        out_size: size_t,
        action: lzma_action,
    ) -> lzma_ret {
        block_encode(
            self, allocator, input, in_pos, in_size, out, out_pos, out_size, action,
        )
    }
    unsafe fn end(&mut self, allocator: *const lzma_allocator) {
        block_encoder_end(self, allocator)
    }
    fn can_update(&self) -> bool {
        true
    }
    unsafe fn update(
        &mut self,
        allocator: *const lzma_allocator,
        filters: FilterChain<'_>,
        reversed_filters: FilterChain<'_>,
    ) -> lzma_ret {
        block_encoder_update(self, allocator, filters, reversed_filters)
    }
}
/// `block` is a pointer because the coder keeps it for later `lzma_code` calls,
/// which store the final sizes and the check through it: it must stay valid
/// until the stream is ended or initialised again.
pub unsafe fn lzma_block_encoder(strm: &mut lzma_stream, block: NonNull<lzma_block>) -> lzma_ret {
    let ret_: lzma_ret = lzma_strm_init(strm);
    if ret_ != LZMA_OK {
        return ret_;
    }
    let ret__0: lzma_ret = lzma_block_encoder_init(
        ::core::ptr::addr_of_mut!((*(*strm).internal).next),
        crate::common::common::lzma_stream_allocator(strm),
        block,
    );
    if ret__0 != LZMA_OK {
        lzma_end(strm);
        return ret__0;
    }
    (*(*strm).internal).supported_actions[LZMA_RUN as usize] = true;
    (*(*strm).internal).supported_actions[LZMA_SYNC_FLUSH as usize] = true;
    (*(*strm).internal).supported_actions[LZMA_FINISH as usize] = true;
    LZMA_OK
}
