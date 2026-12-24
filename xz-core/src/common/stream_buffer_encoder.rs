use crate::buffer::OutBuf;
use crate::common::block_buffer_encoder::{lzma_block_buffer_bound, lzma_block_buffer_encode};
use crate::common::filter_chain::FilterChain;
use crate::common::index_encoder::index_encode_all;
use crate::types::*;
use core::ptr::NonNull;
pub const INDEX_BOUND: u32 = 1 + 1 + 2 * LZMA_VLI_BYTES_MAX + 4 + 3 & !(3);
pub const HEADERS_BOUND: u32 = 2 * LZMA_STREAM_HEADER_SIZE + INDEX_BOUND;
pub fn lzma_stream_buffer_bound(uncompressed_size: size_t) -> size_t {
    let block_bound: size_t = lzma_block_buffer_bound(uncompressed_size) as size_t;
    if block_bound == 0 {
        return 0;
    }
    let stream_bound_max: size_t = core::cmp::min(size_t::MAX, LZMA_VLI_MAX as size_t);
    if stream_bound_max - block_bound < HEADERS_BOUND as size_t {
        return 0;
    }
    block_bound + HEADERS_BOUND as size_t
}
/// # Safety
/// `allocator` must be NULL or valid.
#[inline(always)]
pub unsafe fn lzma_stream_buffer_encode(
    filters: FilterChain<'_>,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: OutBuf<'_>,
    out_pos: &mut size_t,
) -> lzma_ret {
    stream_buffer_encode(
        filters,
        check,
        allocator,
        input,
        out.as_non_null(),
        out_pos,
        out.len(),
    )
}
/// [`lzma_stream_buffer_encode`] with the buffers taken apart, in C's order of
/// arguments, so that the wrapper in xz-sys leaves them where they are.
pub(crate) unsafe fn stream_buffer_encode(
    filters: FilterChain<'_>,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: NonNull<u8>,
    out_pos_ptr: &mut size_t,
    mut out_size: size_t,
) -> lzma_ret {
    if check as c_uint > LZMA_CHECK_ID_MAX as c_uint || *out_pos_ptr > out_size {
        return LZMA_PROG_ERROR;
    }
    if lzma_check_is_supported(check) == 0 {
        return LZMA_UNSUPPORTED_CHECK;
    }
    let mut out_pos: size_t = *out_pos_ptr;
    if out_size - out_pos <= (2 * LZMA_STREAM_HEADER_SIZE) as size_t {
        return LZMA_BUF_ERROR;
    }
    out_size -= LZMA_STREAM_HEADER_SIZE as size_t;
    let mut stream_flags: lzma_stream_flags = lzma_stream_flags {
        version: 0,
        backward_size: 0,
        check: check,
        reserved_enum1: LZMA_RESERVED_ENUM,
        reserved_enum2: LZMA_RESERVED_ENUM,
        reserved_enum3: LZMA_RESERVED_ENUM,
        reserved_enum4: LZMA_RESERVED_ENUM,
        reserved_bool1: 0,
        reserved_bool2: 0,
        reserved_bool3: 0,
        reserved_bool4: 0,
        reserved_bool5: 0,
        reserved_bool6: 0,
        reserved_bool7: 0,
        reserved_bool8: 0,
        reserved_int1: 0,
        reserved_int2: 0,
    };
    // SAFETY: the guard above rejected an output buffer with fewer than
    // 2 * LZMA_STREAM_HEADER_SIZE bytes left, so the header fits. That the
    // caller's pointer really covers out_size is the C contract.
    if lzma_stream_header_encode(&stream_flags, out.add(out_pos).cast().as_mut()) != LZMA_OK {
        return LZMA_PROG_ERROR;
    }
    out_pos += LZMA_STREAM_HEADER_SIZE as size_t;
    let mut block: lzma_block = lzma_block {
        version: 0,
        header_size: 0,
        check: check,
        compressed_size: 0,
        uncompressed_size: 0,
        filters: filters.as_ptr().cast_mut(),
        raw_check: [0; 64],
        reserved_ptr1: core::ptr::null_mut(),
        reserved_ptr2: core::ptr::null_mut(),
        reserved_ptr3: core::ptr::null_mut(),
        reserved_int1: 0,
        reserved_int2: 0,
        reserved_int3: 0,
        reserved_int4: 0,
        reserved_int5: 0,
        reserved_int6: 0,
        reserved_int7: 0,
        reserved_int8: 0,
        reserved_enum1: LZMA_RESERVED_ENUM,
        reserved_enum2: LZMA_RESERVED_ENUM,
        reserved_enum3: LZMA_RESERVED_ENUM,
        reserved_enum4: LZMA_RESERVED_ENUM,
        ignore_check: 0,
        reserved_bool2: 0,
        reserved_bool3: 0,
        reserved_bool4: 0,
        reserved_bool5: 0,
        reserved_bool6: 0,
        reserved_bool7: 0,
        reserved_bool8: 0,
    };
    if !input.is_empty() {
        let ret: lzma_ret = lzma_block_buffer_encode(
            &mut block,
            allocator,
            input,
            OutBuf::from_raw(out, out_size),
            &mut out_pos,
        );
        if ret != LZMA_OK {
            return ret;
        }
    }
    let i: *mut lzma_index = lzma_index_init(allocator);
    if i.is_null() {
        return LZMA_MEM_ERROR;
    }
    let mut ret: lzma_ret = LZMA_OK;
    if !input.is_empty() {
        ret = lzma_index_append(
            &mut *i,
            allocator,
            lzma_block_unpadded_size(&block),
            block.uncompressed_size,
        );
    }
    if ret == LZMA_OK {
        // The encoder makes a slice of the output it is given. The input may lie in
        // the other parts of the buffer, so it gets only what the Index takes.
        stream_flags.backward_size = lzma_index_size(c_ref(i));
        if ((out_size - out_pos) as lzma_vli) < stream_flags.backward_size {
            ret = LZMA_BUF_ERROR;
        } else {
            let mut index_pos: size_t = 0;
            ret = index_encode_all(
                &*i,
                out.add(out_pos).as_ptr(),
                &mut index_pos,
                stream_flags.backward_size as size_t,
            );
            out_pos += index_pos;
        }
    }
    lzma_index_end(NonNull::new_unchecked(i), allocator);
    if ret != LZMA_OK {
        return ret;
    }
    // SAFETY: out_size had LZMA_STREAM_HEADER_SIZE subtracted before the
    // Block was written, so the footer fits in what the guard reserved.
    if lzma_stream_footer_encode(&stream_flags, out.add(out_pos).cast().as_mut()) != LZMA_OK {
        return LZMA_PROG_ERROR;
    }
    out_pos += LZMA_STREAM_HEADER_SIZE as size_t;
    *out_pos_ptr = out_pos;
    LZMA_OK
}
