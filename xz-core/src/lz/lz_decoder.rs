use crate::common::filter_chain::CoderChain;
use crate::lzma::lzma_decoder::lzma_lzma1_decoder;
use crate::lzma::lzma2_decoder::lzma_lzma2_coder;
use crate::types::*;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_lz_options {
    pub dict_size: size_t,
    pub preset_dict: *const u8,
    pub preset_dict_size: size_t,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_coder {
    pub dict: lzma_dict,
    pub lz: lzma_lz_decoder,
    pub next: lzma_next_coder,
    pub next_finished: bool,
    pub this_finished: bool,
    pub temp: lz_decoder_temp_buf,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lz_decoder_temp_buf {
    pub pos: size_t,
    pub size: size_t,
    pub buffer: [u8; LZMA_BUFFER_SIZE as usize],
}
pub const LZMA_BUFFER_SIZE: u32 = 4096;
// The SSE2 dict_repeat in lzma_decoder.rs can copy up to 32 bytes more
// than requested, so the dictionary buffer needs this much extra space
// at the end. Must match the cfg on dict_repeat's non-overlap branch.
#[cfg(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
))]
pub const LZ_DICT_EXTRA: u32 = 32;
#[cfg(not(all(
    any(target_arch = "x86", target_arch = "x86_64"),
    target_feature = "sse2"
)))]
pub const LZ_DICT_EXTRA: u32 = 0;
/// The decoder the LZ layer drives. C dispatches through a table of function
/// pointers stored next to a `void *`; the implementations are LZMA1 and LZMA2
/// and nothing else, so the set is an enum and every call below is a direct
/// one. The pointer is the coder's own state, allocated through
/// `lzma_allocator` and freed by [`lzma_lz_decoder::end`].
#[derive(Copy, Clone)]
pub enum lzma_lz_decoder {
    /// Before the filter's init function fills this in, and after `end`.
    Uninitialized,
    Lzma1(*mut lzma_lzma1_decoder),
    Lzma2(*mut lzma_lzma2_coder),
}

#[cold]
fn uninitialized() -> ! {
    panic!("uninitialized LZ decoder callback")
}

impl lzma_lz_decoder {
    pub unsafe fn code(
        &mut self,
        dict: *mut lzma_dict,
        input: *const u8,
        in_pos: *mut size_t,
        in_size: size_t,
    ) -> lzma_ret {
        match *self {
            Self::Lzma1(coder) => crate::lzma::lzma_decoder::lzma_decode(
                &mut *coder,
                dict,
                input,
                in_pos,
                in_size,
                in_size,
            ),
            Self::Lzma2(coder) => {
                crate::lzma::lzma2_decoder::lzma2_decode(&mut *coder, dict, input, in_pos, in_size)
            }
            Self::Uninitialized => uninitialized(),
        }
    }

    /// As [`code`](Self::code), for the LZMA1 decoder that LZMA2 owns. The input of
    /// `in_readable` bytes doesn't end where the part for that decoder does.
    pub(crate) unsafe fn code_lzma1_part(
        &mut self,
        dict: *mut lzma_dict,
        input: *const u8,
        in_pos: *mut size_t,
        in_size: size_t,
        in_readable: size_t,
    ) -> lzma_ret {
        match *self {
            Self::Lzma1(coder) => crate::lzma::lzma_decoder::lzma_decode(
                &mut *coder,
                dict,
                input,
                in_pos,
                in_size,
                in_readable,
            ),
            _ => uninitialized(),
        }
    }

    /// Only LZMA1 has this, and only LZMA2 calls it, on the LZMA1 decoder it
    /// owns. C stores `NULL` in the other cases and the caller never looks.
    pub unsafe fn reset(&mut self, options: *const c_void) {
        match *self {
            Self::Lzma1(coder) => {
                crate::lzma::lzma_decoder::lzma_decoder_reset(&mut *coder, options)
            }
            _ => {
                debug_assert!(false, "reset on a decoder that has none");
                core::hint::unreachable_unchecked()
            }
        }
    }

    /// See [`lzma_lz_decoder::reset`] for who calls this.
    pub unsafe fn set_uncompressed(&mut self, uncompressed_size: lzma_vli, allow_eopm: bool) {
        match *self {
            Self::Lzma1(coder) => crate::lzma::lzma_decoder::lzma_decoder_uncompressed(
                &mut *coder,
                uncompressed_size,
                allow_eopm,
            ),
            _ => {
                debug_assert!(false, "set_uncompressed on a decoder that has none");
                core::hint::unreachable_unchecked()
            }
        }
    }

    #[inline]
    pub unsafe fn end(&mut self, allocator: Allocator<'_>) {
        match *self {
            Self::Lzma1(coder) => crate::alloc::internal_free(coder, allocator),
            Self::Lzma2(coder) => {
                crate::lzma::lzma2_decoder::lzma2_decoder_end(&mut *coder, allocator);
                crate::alloc::internal_free(coder, allocator);
            }
            Self::Uninitialized => {
                #[cfg(feature = "custom_allocator")]
                crate::alloc::internal_free_bytes(core::ptr::null_mut(), 0, allocator);
            }
        }
        *self = Self::Uninitialized;
    }
}
unsafe fn lz_decoder_reset(coder: *mut lzma_coder) {
    (*coder).dict.pos = LZ_DICT_INIT_POS as size_t;
    (*coder).dict.full = 0;
    *(*coder).dict.buf.add((LZ_DICT_INIT_POS - 1) as size_t) = '\0' as i32 as u8;
    (*coder).dict.has_wrapped = false;
    (*coder).dict.need_reset = false;
}
#[inline(always)]
unsafe fn decode_buffer(
    coder: *mut lzma_coder,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    loop {
        if (*coder).dict.pos == (*coder).dict.size {
            (*coder).dict.pos = LZ_DICT_REPEAT_MAX as size_t;
            (*coder).dict.has_wrapped = true;
            core::ptr::copy_nonoverlapping(
                (*coder)
                    .dict
                    .buf
                    .add((*coder).dict.size - LZ_DICT_REPEAT_MAX as size_t)
                    as *const u8,
                (*coder).dict.buf as *mut u8,
                LZ_DICT_REPEAT_MAX as size_t,
            );
        }
        let dict_start: size_t = (*coder).dict.pos;
        (*coder).dict.limit = (*coder).dict.pos.wrapping_add(
            if out_size.wrapping_sub(*out_pos) < (*coder).dict.size.wrapping_sub((*coder).dict.pos)
            {
                out_size.wrapping_sub(*out_pos)
            } else {
                (*coder).dict.size.wrapping_sub((*coder).dict.pos)
            },
        );
        let ret: lzma_ret = (*coder).lz.code(
            ::core::ptr::addr_of_mut!((*coder).dict),
            input,
            in_pos,
            in_size,
        );
        let copy_size: size_t = (*coder).dict.pos.wrapping_sub(dict_start);
        if copy_size > 0 {
            core::ptr::copy_nonoverlapping(
                (*coder).dict.buf.add(dict_start) as *const u8,
                out.add(*out_pos) as *mut u8,
                copy_size,
            );
        }
        *out_pos = (*out_pos).wrapping_add(copy_size);
        if (*coder).dict.need_reset {
            lz_decoder_reset(coder);
            if ret != LZMA_OK || *out_pos == out_size {
                return ret;
            }
        } else if ret != LZMA_OK || *out_pos == out_size || (*coder).dict.pos < (*coder).dict.size {
            return ret;
        }
    }
}
unsafe fn lz_decode(
    coder: &mut lzma_coder,
    allocator: Allocator<'_>,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    action: lzma_action,
) -> lzma_ret {
    if coder.next.coder.is_none() {
        return decode_buffer(coder, input, in_pos, in_size, out, out_pos, out_size);
    }
    lz_decode_filtered(
        coder, allocator, input, in_pos, in_size, out, out_pos, out_size, action,
    )
}
/// `lz_decode` when the input comes from another filter.
#[inline(never)]
unsafe fn lz_decode_filtered(
    coder: &mut lzma_coder,
    allocator: Allocator<'_>,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    action: lzma_action,
) -> lzma_ret {
    while *out_pos < out_size {
        if !coder.next_finished && coder.temp.pos == coder.temp.size {
            coder.temp.pos = 0;
            coder.temp.size = 0;
            let ret: lzma_ret = coder.next.code(
                allocator,
                input,
                in_pos,
                in_size,
                ::core::ptr::addr_of_mut!(coder.temp.buffer) as *mut u8,
                ::core::ptr::addr_of_mut!(coder.temp.size),
                LZMA_BUFFER_SIZE as size_t,
                action,
            );
            if ret == LZMA_STREAM_END {
                coder.next_finished = true;
            } else if ret != LZMA_OK || coder.temp.size == 0 {
                return ret;
            }
        }
        if coder.this_finished {
            if coder.temp.size != 0 {
                return LZMA_DATA_ERROR;
            }
            if coder.next_finished {
                return LZMA_STREAM_END;
            }
            return LZMA_OK;
        }
        let ret: lzma_ret = decode_buffer(
            coder,
            ::core::ptr::addr_of_mut!(coder.temp.buffer) as *mut u8,
            ::core::ptr::addr_of_mut!(coder.temp.pos),
            coder.temp.size,
            out,
            out_pos,
            out_size,
        );
        if ret == LZMA_STREAM_END {
            coder.this_finished = true;
        } else if ret != LZMA_OK {
            return ret;
        } else if coder.next_finished && *out_pos < out_size {
            return LZMA_DATA_ERROR;
        }
    }
    LZMA_OK
}
unsafe fn lz_decoder_end(coder: &mut lzma_coder, allocator: Allocator<'_>) {
    lzma_next_end(::core::ptr::addr_of_mut!(coder.next), allocator);
    crate::alloc::internal_free_array(
        coder.dict.buf,
        coder.dict.size.wrapping_add(LZ_DICT_EXTRA as size_t),
        allocator,
    );
    coder.lz.end(allocator);
}
pub unsafe fn lzma_lz_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
    lz_init: unsafe fn(
        *mut lzma_lz_decoder,
        Allocator<'_>,
        lzma_vli,
        *const c_void,
        *mut lzma_lz_options,
    ) -> lzma_ret,
) -> lzma_ret {
    let mut coder: *mut lzma_coder = (*next).coder_as::<lzma_coder>();
    if coder.is_null() {
        coder = crate::alloc::internal_alloc_object::<lzma_coder>(allocator);
        if coder.is_null() {
            return LZMA_MEM_ERROR;
        }
        (*next).set_coder(coder);
        (*coder).dict.buf = core::ptr::null_mut();
        (*coder).dict.size = 0;
        (*coder).lz = lzma_lz_decoder::Uninitialized;
        (*coder).next = LZMA_NEXT_CODER_INIT;
    }
    let mut lz_options: lzma_lz_options = lzma_lz_options {
        dict_size: 0,
        preset_dict: core::ptr::null(),
        preset_dict_size: 0,
    };
    let ret: lzma_ret = lz_init(
        ::core::ptr::addr_of_mut!((*coder).lz),
        allocator,
        filters.first().id,
        filters.first().options,
        ::core::ptr::addr_of_mut!(lz_options),
    );
    if ret != LZMA_OK {
        return ret;
    }
    if matches!((*coder).lz, lzma_lz_decoder::Uninitialized) {
        return LZMA_PROG_ERROR;
    }
    if lz_options.dict_size < 4096 {
        lz_options.dict_size = 4096;
    }
    if lz_options.dict_size
        > (isize::MAX as size_t)
            .saturating_sub(15)
            .saturating_sub((2 * LZ_DICT_REPEAT_MAX) as size_t)
            .saturating_sub(LZ_DICT_EXTRA as size_t)
    {
        return LZMA_MEM_ERROR;
    }
    lz_options.dict_size = lz_options.dict_size.wrapping_add(15) & !(15);
    let alloc_size: size_t = lz_options
        .dict_size
        .wrapping_add((2 * LZ_DICT_REPEAT_MAX) as size_t);
    if (*coder).dict.size != alloc_size {
        crate::alloc::internal_free_array(
            (*coder).dict.buf,
            (*coder).dict.size.wrapping_add(LZ_DICT_EXTRA as size_t),
            allocator,
        );
        // If the allocation fails, the next init must not take the size for that
        // of an existing buffer.
        (*coder).dict.size = 0;
        (*coder).dict.buf = crate::alloc::internal_alloc_array::<u8>(
            alloc_size.wrapping_add(LZ_DICT_EXTRA as size_t),
            allocator,
        );
        if (*coder).dict.buf.is_null() {
            return LZMA_MEM_ERROR;
        }
        (*coder).dict.size = alloc_size;
    }
    lz_decoder_reset((*next).coder_as::<lzma_coder>());
    if !lz_options.preset_dict.is_null() && lz_options.preset_dict_size > 0 {
        let copy_size: size_t = if lz_options.preset_dict_size < lz_options.dict_size {
            lz_options.preset_dict_size
        } else {
            lz_options.dict_size
        };
        let offset: size_t = lz_options.preset_dict_size.wrapping_sub(copy_size);
        core::ptr::copy_nonoverlapping(
            lz_options.preset_dict.add(offset) as *const u8,
            (*coder).dict.buf.add((*coder).dict.pos) as *mut u8,
            copy_size,
        );
        (*coder).dict.pos = (*coder).dict.pos.wrapping_add(copy_size);
        (*coder).dict.full = copy_size;
    }
    (*coder).next_finished = false;
    (*coder).this_finished = false;
    (*coder).temp.pos = 0;
    (*coder).temp.size = 0;
    lzma_next_filter_init(
        ::core::ptr::addr_of_mut!((*coder).next),
        allocator,
        filters.rest(),
    )
}
impl NextCoder for lzma_coder {
    unsafe fn code(
        &mut self,
        allocator: Allocator<'_>,
        input: *const u8,
        in_pos: *mut size_t,
        in_size: size_t,
        out: *mut u8,
        out_pos: *mut size_t,
        out_size: size_t,
        action: lzma_action,
    ) -> lzma_ret {
        lz_decode(
            self, allocator, input, in_pos, in_size, out, out_pos, out_size, action,
        )
    }
    unsafe fn end(&mut self, allocator: Allocator<'_>) {
        lz_decoder_end(self, allocator)
    }
}
pub fn lzma_lz_decoder_memusage(dictionary_size: size_t) -> u64 {
    (core::mem::size_of::<lzma_coder>() as u64)
        .wrapping_add(dictionary_size as u64)
        .wrapping_add((2 * LZ_DICT_REPEAT_MAX) as u64)
        .wrapping_add(LZ_DICT_EXTRA as u64)
}

// The allocator of Rust refuses such a size by itself, so this needs one that does not.
#[cfg(all(test, target_pointer_width = "32", feature = "custom_allocator"))]
mod tests {
    use super::*;
    use crate::alloc::{lzma_alloc, lzma_free};
    use crate::common::common::{lzma_next_end, lzma_next_filter_init};
    use crate::lzma::lzma_decoder::LZMA1_DECODER_INIT;
    use core::ptr::NonNull;
    use core::sync::atomic::{AtomicUsize, Ordering};

    /// Keeps the largest request in the `AtomicUsize` behind `opaque`. It answers NULL to
    /// those over `isize::MAX`, so that the test never needs 2 GiB.
    unsafe extern "C" fn recording_alloc(
        opaque: *mut c_void,
        nmemb: size_t,
        size: size_t,
    ) -> *mut c_void {
        let size = nmemb.saturating_mul(size);
        (*opaque.cast::<AtomicUsize>()).fetch_max(size, Ordering::Relaxed);
        if size > isize::MAX as size_t {
            return core::ptr::null_mut();
        }
        lzma_alloc(size, Allocator::from_c(core::ptr::null()))
    }

    unsafe extern "C" fn recording_free(_opaque: *mut c_void, ptr: *mut c_void) {
        lzma_free(ptr, Allocator::from_c(core::ptr::null()))
    }

    #[test]
    fn lz_decoder_init_rejects_dict_larger_than_isize_max() {
        let largest = AtomicUsize::new(0);
        let allocator = lzma_allocator {
            alloc: Some(recording_alloc),
            free: Some(recording_free),
            opaque: core::ptr::addr_of!(largest).cast_mut().cast(),
        };
        // SAFETY: `allocator` outlives the decoder.
        let allocator = unsafe { Allocator::from_ptr(NonNull::from(&allocator)) };
        // SAFETY: all fields are integers or pointers.
        let mut options: lzma_options_lzma = unsafe { core::mem::zeroed() };
        options.dict_size = 1 << 31;
        let filters = [
            lzma_filter_info {
                id: LZMA_FILTER_LZMA1,
                init: LZMA1_DECODER_INIT,
                options: core::ptr::addr_of_mut!(options).cast(),
            },
            lzma_filter_info {
                id: 0,
                init: None,
                options: core::ptr::null_mut(),
            },
        ];
        let mut next = LZMA_NEXT_CODER_INIT;

        let ret = unsafe {
            lzma_next_filter_init(
                &mut next,
                allocator,
                CoderChain::from_ptr(NonNull::from(&filters).cast()),
            )
        };
        unsafe { lzma_next_end(&mut next, allocator) };
        assert_eq!(ret, LZMA_MEM_ERROR);
        let largest = largest.into_inner();
        assert!(largest > 0, "the decoder did not use the allocator");
        assert!(
            largest <= isize::MAX as usize,
            "asked for {largest} bytes, more than isize::MAX"
        );
    }
}
