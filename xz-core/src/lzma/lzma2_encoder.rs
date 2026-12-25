use crate::common::filter_chain::CoderChain;
use crate::lz::lz_encoder::{lzma_lz_encoder_init, lzma_lz_options};
use crate::lzma::lzma_encoder::{
    lzma_lzma_encode, lzma_lzma_encoder_create, lzma_lzma_encoder_reset,
};
use crate::types::*;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_lzma2_coder {
    pub sequence: lzma2_encoder_seq,
    pub lzma: *mut lzma_lzma1_encoder,
    pub opt_cur: lzma_options_lzma,
    pub need_properties: bool,
    pub need_state_reset: bool,
    pub need_dictionary_reset: bool,
    pub uncompressed_size: size_t,
    /// Compressed size of a chunk (excluding headers); this also marks the end
    /// of `buf` in `SEQ_LZMA_COPY`. With uncompressed chunks it is the size of
    /// the second chunk (excluding its header), or zero.
    pub compressed_size: size_t,
    pub buf_pos: size_t,
    pub buf: [u8; 65542],
}
pub type lzma2_encoder_seq = c_uint;
pub const SEQ_UNCOMPRESSED_COPY: lzma2_encoder_seq = 4;
pub const SEQ_UNCOMPRESSED_HEADER: lzma2_encoder_seq = 3;
pub const SEQ_LZMA_COPY: lzma2_encoder_seq = 2;
pub const SEQ_LZMA_ENCODE: lzma2_encoder_seq = 1;
pub const SEQ_INIT: lzma2_encoder_seq = 0;
#[inline]
unsafe fn mf_unencoded(mf: *const lzma_mf) -> u32 {
    (*mf).write_pos - (*mf).read_pos + (*mf).read_ahead
}
#[inline]
unsafe fn mf_read(
    mf: *mut lzma_mf,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    back: size_t,
    left: *mut size_t,
) {
    let out_avail: size_t = out_size - *out_pos;
    let copy_size: size_t = if out_avail < *left { out_avail } else { *left };
    debug_assert!((*mf).read_ahead == 0);
    debug_assert!((*mf).read_pos as size_t >= back + *left);
    core::ptr::copy_nonoverlapping(
        (*mf)
            .buffer
            .add((*mf).read_pos as size_t)
            .sub(back)
            .sub(*left) as *const u8,
        out.add(*out_pos) as *mut u8,
        copy_size,
    );
    *out_pos += copy_size;
    *left -= copy_size;
}
pub const LZMA2_UNCOMPRESSED_MAX: c_uint = 1u32 << 21;
pub const LZMA2_HEADER_MAX: u32 = 6;
unsafe fn lzma2_header_lzma(coder: *mut lzma_lzma2_coder) {
    let mut pos: size_t = 0;
    if (*coder).need_properties {
        pos = 0;
        if (*coder).need_dictionary_reset {
            (*coder).buf[pos as usize] = (0x80 + ((3) << 5)) as u8;
        } else {
            (*coder).buf[pos as usize] = (0x80 + ((2) << 5)) as u8;
        }
    } else {
        pos = 1;
        if (*coder).need_state_reset {
            (*coder).buf[pos as usize] = (0x80 + (1 << 5)) as u8;
        } else {
            (*coder).buf[pos as usize] = 0x80 as u8;
        }
    }
    (*coder).buf_pos = pos;
    let mut size: size_t = (*coder).uncompressed_size - 1;
    (*coder).buf[pos as usize] = ((*coder).buf[pos as usize] as size_t + (size >> 16)) as u8;
    pos += 1;
    (*coder).buf[pos as usize] = (size >> 8 & 0xff) as u8;
    pos += 1;
    (*coder).buf[pos as usize] = (size & 0xff) as u8;
    pos += 1;
    size = (*coder).compressed_size - 1;
    (*coder).buf[pos as usize] = (size >> 8) as u8;
    pos += 1;
    (*coder).buf[pos as usize] = (size & 0xff) as u8;
    pos += 1;
    if (*coder).need_properties {
        lzma_lzma_lclppb_encode(
            ::core::ptr::addr_of_mut!((*coder).opt_cur),
            (::core::ptr::addr_of_mut!((*coder).buf) as *mut u8).add(pos),
        );
    }
    (*coder).need_properties = false;
    (*coder).need_state_reset = false;
    (*coder).need_dictionary_reset = false;
    (*coder).compressed_size += LZMA2_HEADER_MAX as size_t;
}
unsafe fn lzma2_header_uncompressed(coder: *mut lzma_lzma2_coder) {
    debug_assert!((*coder).uncompressed_size > 0);
    debug_assert!((*coder).uncompressed_size <= LZMA2_CHUNK_MAX as size_t);
    if (*coder).need_dictionary_reset {
        (*coder).buf[0] = 1;
    } else {
        (*coder).buf[0] = 2;
    }
    (*coder).need_dictionary_reset = false;
    (*coder).buf[1] = ((*coder).uncompressed_size - 1 >> 8) as u8;
    (*coder).buf[2] = ((*coder).uncompressed_size - 1 & 0xff) as u8;
    (*coder).buf_pos = 0;
}
/// Gives up on compressing the chunk and prepares to copy it from the history.
unsafe fn start_uncompressed(coder: &mut lzma_lzma2_coder, mf: *mut lzma_mf) {
    coder.uncompressed_size += (*mf).read_ahead as size_t;
    (*mf).read_ahead = 0;
    debug_assert!(coder.uncompressed_size <= LZMA2_UNCOMPRESSED_MAX as size_t);
    // What the encoder has read ahead can take the chunk past the 64 KiB that an
    // uncompressed chunk can hold. The rest goes to a second chunk.
    if coder.uncompressed_size > LZMA2_CHUNK_MAX as size_t {
        coder.compressed_size = coder.uncompressed_size - LZMA2_CHUNK_MAX as size_t;
        debug_assert!(coder.compressed_size < LZMA2_CHUNK_MAX as size_t);
        coder.uncompressed_size = LZMA2_CHUNK_MAX as size_t;
    } else {
        coder.compressed_size = 0;
    }
    lzma2_header_uncompressed(coder);
    coder.need_state_reset = true;
    coder.sequence = SEQ_UNCOMPRESSED_HEADER;
}
pub(crate) unsafe fn lzma2_encode(
    coder: &mut lzma_lzma2_coder,
    mf: *mut lzma_mf,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    while *out_pos < out_size {
        match coder.sequence {
            0 => {
                if mf_unencoded(mf) == 0 {
                    if (*mf).action == LZMA_FINISH {
                        *out.add(*out_pos) = 0;
                        *out_pos += 1;
                    }
                    return if (*mf).action == LZMA_RUN {
                        LZMA_OK
                    } else {
                        LZMA_STREAM_END
                    };
                }
                if coder.need_state_reset {
                    let ret_: lzma_ret = lzma_lzma_encoder_reset(
                        coder.lzma,
                        ::core::ptr::addr_of_mut!(coder.opt_cur),
                    );
                    if ret_ != LZMA_OK {
                        return ret_;
                    }
                }
                coder.uncompressed_size = 0;
                coder.compressed_size = 0;
                coder.sequence = SEQ_LZMA_ENCODE;
            }
            1 | 2 => {}
            3 => {
                lzma_bufcpy(
                    ::core::ptr::addr_of_mut!(coder.buf) as *mut u8,
                    ::core::ptr::addr_of_mut!(coder.buf_pos),
                    LZMA2_HEADER_UNCOMPRESSED as size_t,
                    out,
                    out_pos,
                    out_size,
                );
                if coder.buf_pos != LZMA2_HEADER_UNCOMPRESSED as size_t {
                    return LZMA_OK;
                }
                coder.sequence = SEQ_UNCOMPRESSED_COPY;
            }
            4 | 5 => {}
            _ => return LZMA_PROG_ERROR,
        }
        if coder.sequence == SEQ_UNCOMPRESSED_COPY {
            mf_read(
                mf,
                out,
                out_pos,
                out_size,
                coder.compressed_size,
                ::core::ptr::addr_of_mut!(coder.uncompressed_size),
            );
            if coder.uncompressed_size != 0 {
                return LZMA_OK;
            }
            if coder.compressed_size > 0 {
                coder.uncompressed_size = coder.compressed_size;
                coder.compressed_size = 0;
                lzma2_header_uncompressed(coder);
                coder.sequence = SEQ_UNCOMPRESSED_HEADER;
            } else {
                coder.sequence = SEQ_INIT;
            }
            continue;
        }
        if coder.sequence == SEQ_LZMA_ENCODE {
            let left: u32 = ((LZMA2_UNCOMPRESSED_MAX as size_t) - coder.uncompressed_size) as u32;
            let limit: u32 = if left < (*mf).match_len_max {
                0
            } else {
                (*mf).read_pos - (*mf).read_ahead + left - (*mf).match_len_max
            };
            let read_start: u32 = (*mf).read_pos - (*mf).read_ahead;
            let ret: lzma_ret = lzma_lzma_encode(
                coder.lzma,
                mf,
                (::core::ptr::addr_of_mut!(coder.buf) as *mut u8).offset(LZMA2_HEADER_MAX as isize),
                ::core::ptr::addr_of_mut!(coder.compressed_size),
                LZMA2_CHUNK_MAX as size_t,
                limit,
            );
            coder.uncompressed_size += ((*mf).read_pos - (*mf).read_ahead - read_start) as size_t;
            if ret != LZMA_STREAM_END {
                return LZMA_OK;
            }
            if coder.compressed_size >= coder.uncompressed_size {
                start_uncompressed(coder, mf);
                continue;
            }
            lzma2_header_lzma(coder);
            coder.sequence = SEQ_LZMA_COPY;
        }
        if coder.sequence == SEQ_LZMA_COPY {
            lzma_bufcpy(
                ::core::ptr::addr_of_mut!(coder.buf) as *mut u8,
                ::core::ptr::addr_of_mut!(coder.buf_pos),
                coder.compressed_size,
                out,
                out_pos,
                out_size,
            );
            if coder.buf_pos != coder.compressed_size {
                return LZMA_OK;
            }
            coder.sequence = SEQ_INIT;
        }
    }
    LZMA_OK
}
pub(crate) unsafe fn lzma2_encoder_end(
    coder: &mut lzma_lzma2_coder,
    allocator: *const lzma_allocator,
) {
    crate::alloc::internal_free(coder.lzma, allocator);
}
pub(crate) unsafe fn lzma2_encoder_options_update(
    coder: &mut lzma_lzma2_coder,
    filter: &lzma_filter,
) -> lzma_ret {
    if (*filter).options.is_null() || coder.sequence != SEQ_INIT {
        return LZMA_PROG_ERROR;
    }
    let opt: *const lzma_options_lzma = (*filter).options as *const lzma_options_lzma;
    if coder.opt_cur.lc != (*opt).lc
        || coder.opt_cur.lp != (*opt).lp
        || coder.opt_cur.pb != (*opt).pb
    {
        if (*opt).lc > LZMA_LCLP_MAX
            || (*opt).lp > LZMA_LCLP_MAX
            || (*opt).lc + (*opt).lp > LZMA_LCLP_MAX
            || (*opt).pb > LZMA_PB_MAX
        {
            return LZMA_OPTIONS_ERROR;
        }
        coder.opt_cur.lc = (*opt).lc;
        coder.opt_cur.lp = (*opt).lp;
        coder.opt_cur.pb = (*opt).pb;
        coder.need_properties = true;
        coder.need_state_reset = true;
    }
    LZMA_OK
}
unsafe fn lzma2_encoder_init(
    lz: *mut lzma_lz_encoder,
    allocator: *const lzma_allocator,
    _id: lzma_vli,
    options: *const c_void,
    lz_options: *mut lzma_lz_options,
) -> lzma_ret {
    if options.is_null() {
        return LZMA_PROG_ERROR;
    }
    let mut coder: *mut lzma_lzma2_coder = match *lz {
        lzma_lz_encoder::Lzma2(coder) => coder,
        _ => core::ptr::null_mut(),
    };
    if coder.is_null() {
        coder = crate::alloc::internal_alloc_object::<lzma_lzma2_coder>(allocator);
        if coder.is_null() {
            return LZMA_MEM_ERROR;
        }
        *lz = lzma_lz_encoder::Lzma2(coder);
        (*coder).lzma = core::ptr::null_mut();
    }
    (*coder).opt_cur = *(options as *const lzma_options_lzma);
    (*coder).sequence = SEQ_INIT;
    (*coder).need_properties = true;
    (*coder).need_state_reset = false;
    (*coder).need_dictionary_reset =
        (*coder).opt_cur.preset_dict.is_null() || (*coder).opt_cur.preset_dict_size == 0;
    let ret_: lzma_ret = lzma_lzma_encoder_create(
        &mut (*coder).lzma,
        allocator,
        0x21,
        ::core::ptr::addr_of_mut!((*coder).opt_cur),
        lz_options,
    );
    if ret_ != LZMA_OK {
        return ret_;
    }
    // Uncompressed chunks are copied from the history, so there must be enough
    // of it: a whole chunk and what the encoder may have read ahead, because
    // move_window() might be called in the middle of such a chunk.
    let history_min: size_t = LZMA2_CHUNK_MAX as size_t + (*lz_options).after_size;
    if (*lz_options).before_size + (*lz_options).dict_size < history_min {
        (*lz_options).before_size = history_min - (*lz_options).dict_size;
    }
    LZMA_OK
}
pub(crate) unsafe fn lzma_lzma2_encoder_init(
    next: *mut lzma_next_coder,
    allocator: *const lzma_allocator,
    filters: CoderChain<'_>,
) -> lzma_ret {
    lzma_lz_encoder_init(
        next,
        allocator,
        filters,
        lzma2_encoder_init
            as unsafe fn(
                *mut lzma_lz_encoder,
                *const lzma_allocator,
                lzma_vli,
                *const c_void,
                *mut lzma_lz_options,
            ) -> lzma_ret,
    )
}
pub(crate) unsafe fn lzma_lzma2_encoder_memusage(options: *const c_void) -> u64 {
    let lzma_mem: u64 = lzma_lzma_encoder_memusage(options) as u64;
    if lzma_mem == UINT64_MAX {
        return UINT64_MAX;
    }
    (core::mem::size_of::<lzma_lzma2_coder>() as u64) + lzma_mem
}
pub(crate) unsafe fn lzma_lzma2_props_encode(options: *const c_void, out: *mut u8) -> lzma_ret {
    if options.is_null() {
        return LZMA_PROG_ERROR;
    }
    let opt: *const lzma_options_lzma = options as *const lzma_options_lzma;
    let mut d: u32 = if (*opt).dict_size > 4096 {
        (*opt).dict_size
    } else {
        4096
    };
    d -= 1;
    d |= d >> 2;
    d |= d >> 3;
    d |= d >> 4;
    d |= d >> 8;
    d |= d >> 16;
    if d == UINT32_MAX {
        *out = 40;
    } else {
        *out = (get_dist_slot(d + 1) - 24) as u8;
    }
    LZMA_OK
}
pub(crate) unsafe fn lzma_lzma2_block_size(options: *const c_void) -> u64 {
    let opt: *const lzma_options_lzma = options as *const lzma_options_lzma;
    if (*opt).dict_size < LZMA_DICT_SIZE_MIN as u32 || (*opt).dict_size > (1u32 << 30) + (1 << 29) {
        return UINT64_MAX;
    }
    if ((*opt).dict_size as u64) * 3 > 1 << 20 {
        ((*opt).dict_size as u64) * 3
    } else {
        1 << 20
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lz::lz_encoder_mf::{lzma_mf_bt4_find, lzma_mf_bt4_skip};

    /// Encodes the last `chunk + read_ahead` bytes of `history` as uncompressed
    /// data, `step` bytes of output at a time.
    fn encode_uncompressed(
        history: &mut [u8],
        chunk: usize,
        read_ahead: usize,
        step: usize,
    ) -> Vec<u8> {
        unsafe {
            let mut coder: Box<lzma_lzma2_coder> = Box::new(core::mem::zeroed());
            let mut mf: lzma_mf = lzma_mf_s {
                buffer: history.as_mut_ptr(),
                size: history.len() as u32,
                keep_size_before: 0,
                keep_size_after: 0,
                offset: 0,
                read_pos: history.len() as u32,
                read_ahead: read_ahead as u32,
                read_limit: 0,
                write_pos: history.len() as u32,
                pending: 0,
                find: lzma_mf_bt4_find,
                skip: lzma_mf_bt4_skip,
                hash: core::ptr::null_mut(),
                son: core::ptr::null_mut(),
                cyclic_pos: 0,
                cyclic_size: 0,
                hash_mask: 0,
                depth: 0,
                nice_len: 0,
                match_len_max: 0,
                action: LZMA_RUN,
                hash_count: 0,
                sons_count: 0,
            };
            coder.uncompressed_size = chunk;
            coder.need_dictionary_reset = true;
            start_uncompressed(&mut coder, &mut mf);

            let mut out = vec![0; history.len() + 100];
            let mut out_pos = 0;
            loop {
                let limit = out_pos + step;
                let ret = lzma2_encode(&mut coder, &mut mf, out.as_mut_ptr(), &mut out_pos, limit);
                assert_eq!(ret, LZMA_OK);
                if out_pos < limit {
                    break;
                }
            }
            assert_eq!(coder.sequence, SEQ_INIT);
            assert!(coder.need_state_reset);
            out.truncate(out_pos);
            out
        }
    }

    // Upstream has no input that takes the encoder past 64 KiB, so this starts
    // from the state the encoder would be in.
    #[test]
    fn uncompressed_data_over_64_kib_takes_two_chunks() {
        const MAX: usize = LZMA2_CHUNK_MAX as usize;
        let mut history: Vec<u8> = (0..MAX + 5000).map(|i| (i * 31 >> 3) as u8).collect();
        for step in [1, 7, 4096, MAX + 3, MAX + 4, 2 * MAX] {
            for (chunk, read_ahead) in [
                (1, 0),
                (61450, 4086),
                (61450, 4087),
                (61450, 4300),
                (MAX, 4400),
            ] {
                let size = chunk + read_ahead;
                let start = history.len() - size;
                let out = encode_uncompressed(&mut history, chunk, read_ahead, step);

                let mut data = Vec::new();
                let mut chunks = 0;
                let mut rest = &out[..];
                while !rest.is_empty() {
                    assert_eq!(rest[0], if chunks == 0 { 1 } else { 2 });
                    let size = usize::from(rest[1]) * 256 + usize::from(rest[2]) + 1;
                    data.extend_from_slice(&rest[3..3 + size]);
                    rest = &rest[3 + size..];
                    chunks += 1;
                }
                assert_eq!(chunks, size.div_ceil(MAX));
                assert!(data == history[start..]);
            }
        }
    }
}
