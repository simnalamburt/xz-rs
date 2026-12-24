//! liblzma-sys compatible API layer backed by pure Rust xz-core
//!
//! Re-exports symbols from xz-core with the same names and signatures
//! as liblzma-sys, enabling drop-in replacement.
//!
#![allow(
    non_camel_case_types,
    non_snake_case,
    non_upper_case_globals,
    unsafe_op_in_unsafe_fn,
    unused_imports,
    clippy::all
)]

//! Because c2rust generates per-file type definitions, this layer provides
//! canonical types and thin wrapper functions that cast between structurally
//! identical `#[repr(C)]` types.

#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use libc::size_t;
#[cfg(not(all(target_family = "wasm", target_os = "unknown")))]
use libc::{c_char, c_int, c_uchar, c_uint, c_void};
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use std::os::raw::{c_char, c_int, c_uchar, c_uint, c_void};
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
type wasm_size_t = usize;
#[cfg(all(target_family = "wasm", target_os = "unknown"))]
use self::wasm_size_t as size_t;
use core::ffi::CStr;
use core::ptr::NonNull;
use xz_core::buffer::{InBuf, OutBuf};
use xz_core::common::filter_chain::FilterChain;

/************************
 * Canonical type aliases
 ************************/

/*
 * Match liblzma-sys' platform-dependent C enum ABI directly.
 */
#[cfg(target_env = "msvc")]
type c_enum = c_int;
#[cfg(not(target_env = "msvc"))]
type c_enum = c_uint;

pub type lzma_ret = c_enum;
pub type lzma_action = c_enum;
pub type lzma_check = c_enum;
pub type lzma_mode = c_enum;
pub type lzma_match_finder = c_enum;
pub type lzma_bool = c_uchar;
pub type lzma_vli = u64;
pub type lzma_delta_type = c_enum;

/****************************
 * Canonical struct re-exports
 ****************************/
pub use xz_core::common::index_hash::lzma_index_hash;
pub use xz_core::types::lzma_allocator;
pub use xz_core::types::lzma_block;
pub use xz_core::types::lzma_filter;
pub use xz_core::types::lzma_index;
pub use xz_core::types::lzma_index_iter;
pub use xz_core::types::lzma_index_iter_mode;
pub use xz_core::types::lzma_mt;
pub use xz_core::types::lzma_options_lzma;
pub use xz_core::types::lzma_stream;
pub use xz_core::types::lzma_stream_flags;
pub use xz_core::types::{
    LZMA_INDEX_ITER_ANY, LZMA_INDEX_ITER_BLOCK, LZMA_INDEX_ITER_NONEMPTY_BLOCK,
    LZMA_INDEX_ITER_STREAM,
};

fn normalize_c_allocator(allocator: *const lzma_allocator) -> *const lzma_allocator {
    xz_core::alloc::allocator_or_c(allocator.cast()).cast()
}

/// xz-core takes the stream by reference. C hands over a pointer, and every
/// call that documents a NULL `strm` answers it differently, so the test is
/// here and each caller turns `None` into that call's documented answer.
///
/// A C caller may also leave `allocator` NULL to mean malloc/free, which is
/// the other contract xz-core does not carry.
unsafe fn c_stream<'a>(strm: *mut lzma_stream) -> Option<&'a mut lzma_stream> {
    let strm = unsafe { strm.as_mut()? };
    if strm.allocator.is_null() {
        strm.allocator = xz_core::alloc::c_allocator_ptr().cast();
    }
    Some(strm)
}

/// What C leaves behind when a coder's init function rejects an argument. The
/// `lzma_next_strm_init` macro runs `lzma_strm_init` first and `lzma_end` on
/// failure, so the stream is initialised and ended again, its totals reset and
/// its coder freed, before `LZMA_PROG_ERROR` reaches the caller. A wrapper here
/// that answers the argument itself never reaches the init function, so it ends
/// the stream through this instead of returning the error directly.
#[cold]
#[inline(never)]
unsafe fn strm_init_failed(strm: &mut lzma_stream) -> lzma_ret {
    let ret = unsafe { xz_core::common::common::lzma_strm_init(strm) };
    if ret != LZMA_OK {
        return ret;
    }
    unsafe { xz_core::common::common::lzma_end(strm) };
    LZMA_PROG_ERROR
}

/// Turns a pointer the C API never NULL-tests into a reference. Without
/// `extra-safety` this is the same unchecked dereference C performs. With it,
/// NULL panics, which aborts across the C ABI instead of being undefined.
#[inline(always)]
unsafe fn c_ref<'a, T>(ptr: *const T) -> &'a T {
    #[cfg(feature = "extra-safety")]
    {
        unsafe { ptr.as_ref() }.expect("NULL pointer passed to xz-sys")
    }
    #[cfg(not(feature = "extra-safety"))]
    {
        unsafe { &*ptr }
    }
}

#[inline(always)]
unsafe fn c_mut<'a, T>(ptr: *mut T) -> &'a mut T {
    #[cfg(feature = "extra-safety")]
    {
        unsafe { ptr.as_mut() }.expect("NULL pointer passed to xz-sys")
    }
    #[cfg(not(feature = "extra-safety"))]
    {
        unsafe { &mut *ptr }
    }
}

#[repr(C)]
pub struct lzma_options_bcj {
    pub start_offset: u32,
}

#[repr(C)]
pub struct lzma_options_delta {
    pub r#type: lzma_delta_type,
    pub dist: u32,
    pub reserved_int1: u32,
    pub reserved_int2: u32,
    pub reserved_int3: u32,
    pub reserved_int4: u32,
    pub reserved_ptr1: *mut c_void,
    pub reserved_ptr2: *mut c_void,
}

pub use xz_core::common::common_types::lzma_internal_s as lzma_internal;

/******************
 * Basic Features *
 ******************/

/* `lzma/version.h`: compile-time version constants */
pub const LZMA_VERSION_MAJOR: u32 = xz_core::common::common::LZMA_VERSION_MAJOR as u32;
pub const LZMA_VERSION_MINOR: u32 = xz_core::common::common::LZMA_VERSION_MINOR as u32;
pub const LZMA_VERSION_PATCH: u32 = xz_core::common::common::LZMA_VERSION_PATCH as u32;
pub const LZMA_VERSION: u32 = xz_core::common::common::LZMA_VERSION as u32;

/* `lzma/base.h`: return codes */
pub use xz_core::types::{
    LZMA_BUF_ERROR, LZMA_DATA_ERROR, LZMA_FORMAT_ERROR, LZMA_GET_CHECK, LZMA_MEM_ERROR,
    LZMA_MEMLIMIT_ERROR, LZMA_NO_CHECK, LZMA_OK, LZMA_OPTIONS_ERROR, LZMA_PROG_ERROR,
    LZMA_SEEK_NEEDED, LZMA_STREAM_END, LZMA_UNSUPPORTED_CHECK,
};

/* `lzma/base.h`: actions */
pub use xz_core::types::{
    LZMA_FINISH, LZMA_FULL_BARRIER, LZMA_FULL_FLUSH, LZMA_RUN, LZMA_SYNC_FLUSH,
};

/* `lzma/vli.h`: backward size / VLI */
pub const LZMA_BACKWARD_SIZE_MIN: lzma_vli = xz_core::types::LZMA_BACKWARD_SIZE_MIN as lzma_vli;
pub const LZMA_BACKWARD_SIZE_MAX: lzma_vli = xz_core::types::LZMA_BACKWARD_SIZE_MAX as lzma_vli;
pub use xz_core::types::{LZMA_VLI_MAX, LZMA_VLI_UNKNOWN};
pub const LZMA_VLI_BYTES_MAX: usize = xz_core::types::LZMA_VLI_BYTES_MAX as usize;

/* `lzma/check.h`: check types */
pub use xz_core::types::{LZMA_CHECK_CRC32, LZMA_CHECK_CRC64, LZMA_CHECK_NONE, LZMA_CHECK_SHA256};
pub const LZMA_CHECK_ID_MAX: u32 = xz_core::types::LZMA_CHECK_ID_MAX as u32;
pub const LZMA_CHECK_SIZE_MAX: u32 = xz_core::types::LZMA_CHECK_SIZE_MAX as u32;

/***********
 * Filters *
 ***********/

/* `lzma/lzma12.h`: modes / match finders */
pub use xz_core::types::{
    LZMA_MF_BT2, LZMA_MF_BT3, LZMA_MF_BT4, LZMA_MF_HC3, LZMA_MF_HC4, LZMA_MODE_FAST,
    LZMA_MODE_NORMAL,
};

/* `lzma/filter.h`: filter IDs */
pub use xz_core::types::{
    LZMA_FILTER_ARM, LZMA_FILTER_ARM64, LZMA_FILTER_ARMTHUMB, LZMA_FILTER_DELTA, LZMA_FILTER_IA64,
    LZMA_FILTER_LZMA1, LZMA_FILTER_LZMA2, LZMA_FILTER_POWERPC, LZMA_FILTER_RISCV,
    LZMA_FILTER_SPARC, LZMA_FILTER_X86,
};
pub const LZMA_FILTERS_MAX: u32 = xz_core::types::LZMA_FILTERS_MAX as u32;
pub const LZMA_DELTA_DIST_MIN: u32 = xz_core::types::LZMA_DELTA_DIST_MIN as u32;
pub const LZMA_DELTA_DIST_MAX: u32 = xz_core::types::LZMA_DELTA_DIST_MAX as u32;
pub const LZMA_DELTA_TYPE_BYTE: lzma_delta_type =
    xz_core::types::LZMA_DELTA_TYPE_BYTE as lzma_delta_type;

/*********************
 * Container Formats *
 *********************/

/* `lzma/container.h`: decoder flags */
pub use xz_core::types::{
    LZMA_CONCATENATED, LZMA_IGNORE_CHECK, LZMA_TELL_ANY_CHECK, LZMA_TELL_NO_CHECK,
    LZMA_TELL_UNSUPPORTED_CHECK,
};

/* `lzma/container.h`: presets / option limits */
pub const LZMA_PRESET_DEFAULT: u32 = xz_core::common::string_conversion::LZMA_PRESET_DEFAULT as u32;
pub const LZMA_PRESET_LEVEL_MASK: u32 =
    xz_core::lzma::lzma_encoder_presets::LZMA_PRESET_LEVEL_MASK as u32;
pub const LZMA_PRESET_EXTREME: u32 = xz_core::types::LZMA_PRESET_EXTREME as u32;
pub const LZMA_DICT_SIZE_MIN: u32 = xz_core::types::LZMA_DICT_SIZE_MIN as u32;
pub const LZMA_DICT_SIZE_DEFAULT: u32 =
    xz_core::common::string_conversion::LZMA_DICT_SIZE_DEFAULT as u32;
pub const LZMA_LCLP_MIN: u32 = xz_core::common::string_conversion::LZMA_LCLP_MIN as u32;
pub const LZMA_LCLP_MAX: u32 = xz_core::types::LZMA_LCLP_MAX as u32;
pub const LZMA_LC_DEFAULT: u32 = xz_core::lzma::lzma_encoder_presets::LZMA_LC_DEFAULT as u32;
pub const LZMA_LP_DEFAULT: u32 = xz_core::lzma::lzma_encoder_presets::LZMA_LP_DEFAULT as u32;
pub const LZMA_PB_MIN: u32 = xz_core::common::string_conversion::LZMA_PB_MIN as u32;
pub const LZMA_PB_MAX: u32 = xz_core::types::LZMA_PB_MAX as u32;
pub const LZMA_PB_DEFAULT: u32 = xz_core::lzma::lzma_encoder_presets::LZMA_PB_DEFAULT as u32;

/*********************
 * Advanced Features *
 *********************/

/* `lzma/stream_flags.h`: stream header size */
pub const LZMA_STREAM_HEADER_SIZE: u32 = xz_core::types::LZMA_STREAM_HEADER_SIZE as u32;
pub const LZMA_BLOCK_HEADER_SIZE_MIN: u32 =
    xz_core::common::block_util::LZMA_BLOCK_HEADER_SIZE_MIN as u32;
pub const LZMA_BLOCK_HEADER_SIZE_MAX: u32 = xz_core::types::LZMA_BLOCK_HEADER_SIZE_MAX as u32;

/*******************
 * Function Wrappers
 *******************/

/*
 * Wrappers follow `lzma.h`'s public subheader layout where practical.
 * They cast to canonical Rust implementation types and forward the call.
 */

/******************
 * Basic Features *
 ******************/

/* `lzma/version.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_version_number() -> u32 {
    xz_core::common::common::lzma_version_number()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_version_string() -> *const c_char {
    xz_core::common::common::lzma_version_string()
}

/* `lzma/base.h`: common stream API */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_code(strm: *mut lzma_stream, action: lzma_action) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::common::lzma_code(strm, action)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_end(strm: *mut lzma_stream) {
    // C documents lzma_end(NULL) as doing nothing.
    if let Some(strm) = c_stream(strm) {
        xz_core::common::common::lzma_end(strm);
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_memlimit_get(strm: *const lzma_stream) -> u64 {
    // Read-only accessor: never allocates, so the allocator is left as-is.
    match strm.as_ref() {
        Some(strm) => xz_core::common::common::lzma_memlimit_get(strm),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_memlimit_set(strm: *mut lzma_stream, new_memlimit: u64) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::common::lzma_memlimit_set(strm, new_memlimit)
}

/* `lzma/base.h`: allocation helpers */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_alloc(size: size_t, allocator: *const lzma_allocator) -> *mut c_void {
    xz_core::common::common::lzma_alloc(size, normalize_c_allocator(allocator))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_alloc_zero(
    size: size_t,
    allocator: *const lzma_allocator,
) -> *mut c_void {
    xz_core::common::common::lzma_alloc_zero(size, normalize_c_allocator(allocator))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_free(ptr: *mut c_void, allocator: *const lzma_allocator) {
    xz_core::common::common::lzma_free(ptr, normalize_c_allocator(allocator))
}

/* `lzma/base.h`: progress / memusage */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_get_progress(
    strm: *mut lzma_stream,
    progress_in: *mut u64,
    progress_out: *mut u64,
) {
    let (progress_in, progress_out) = (c_mut(progress_in), c_mut(progress_out));
    match c_stream(strm) {
        Some(strm) => {
            xz_core::common::common::lzma_get_progress(strm, progress_in, progress_out);
        }
        // A stream that was never initialised has made no progress.
        None => {
            *progress_in = 0;
            *progress_out = 0;
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_memusage(strm: *const lzma_stream) -> u64 {
    // Read-only accessor: never allocates, so the allocator is left as-is.
    match strm.as_ref() {
        Some(strm) => xz_core::common::common::lzma_memusage(strm),
        None => 0,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_get_check(strm: *const lzma_stream) -> lzma_check {
    // Read-only accessor: never allocates, so the allocator is left as-is.
    match strm.as_ref() {
        Some(strm) => xz_core::common::common::lzma_get_check(strm),
        None => LZMA_CHECK_NONE,
    }
}

/* `lzma/vli.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_vli_encode(
    vli: lzma_vli,
    vli_pos: *mut size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    xz_core::common::vli_encoder::lzma_vli_encode(
        vli,
        vli_pos.as_mut(),
        c_slice_mut(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_vli_decode(
    vli: *mut lzma_vli,
    vli_pos: *mut size_t,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    xz_core::common::vli_decoder::lzma_vli_decode(
        c_mut(vli),
        vli_pos.as_mut(),
        c_slice(input, in_size),
        c_mut(in_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_vli_size(vli: lzma_vli) -> u32 {
    xz_core::common::vli_size::lzma_vli_size(vli)
}

/* `lzma/check.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_check_is_supported(check: lzma_check) -> lzma_bool {
    xz_core::check::check::lzma_check_is_supported(check)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_check_size(check: lzma_check) -> u32 {
    xz_core::check::check::lzma_check_size(check)
}

/// xz-core takes buffers as slices. C hands over a pointer and a size, and
/// allows the pointer to be NULL when the size is zero, which `from_raw_parts`
/// does not. This is the boundary where that contract stops being checkable,
/// so it is reconstructed here rather than carried into xz-core.
///
/// # Safety
/// `buf` must be readable for `size` bytes, or `size` must be zero.
unsafe fn c_slice<'a>(buf: *const u8, size: size_t) -> &'a [u8] {
    if size == 0 {
        &[]
    } else {
        core::slice::from_raw_parts(buf, size)
    }
}

/// C's answer to a NULL argument. Out of line, so that a call that passes none
/// pays for the tests only; `black_box` keeps the compiler from loading the answer
/// ahead of them.
#[cold]
#[inline(never)]
fn null_argument() -> lzma_ret {
    core::hint::black_box(LZMA_PROG_ERROR)
}

/// The input of a single-call encoder. C accepts NULL only for an empty one.
///
/// # Safety
/// `input` must be NULL or readable for `size` bytes.
#[inline(always)]
unsafe fn c_input<'a>(input: *const u8, size: size_t) -> Option<&'a [u8]> {
    if input.is_null() {
        return if size == 0 { Some(&[]) } else { None };
    }
    Some(core::slice::from_raw_parts(input, size))
}

/// Calls a single-call decoder with C's buffers. C accepts NULL for a buffer with
/// nothing left after its position; it is passed on as an empty one.
///
/// # Safety
/// The pointers must be NULL or valid, the buffers up to their sizes.
#[inline(always)]
unsafe fn decode_buffers(
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    decode: impl FnOnce(InBuf<'_>, &mut size_t, OutBuf<'_>, &mut size_t) -> lzma_ret,
) -> lzma_ret {
    if in_pos.is_null() || out_pos.is_null() {
        return null_argument();
    }
    let (mut no_input, mut no_output);
    let (mut in_pos, mut out_pos) = (c_mut(in_pos), c_mut(out_pos));
    let input = if let Some(input) = NonNull::new(input.cast_mut()) {
        InBuf::from_raw(input, in_size)
    } else if *in_pos == in_size {
        no_input = 0;
        in_pos = &mut no_input;
        InBuf::from(&[][..])
    } else {
        return null_argument();
    };
    let out = if let Some(out) = NonNull::new(out) {
        OutBuf::from_raw(out, out_size)
    } else if *out_pos == out_size {
        no_output = 0;
        out_pos = &mut no_output;
        OutBuf::from(&mut [][..] as &mut [u8])
    } else {
        return null_argument();
    };
    decode(input, in_pos, out, out_pos)
}

/// Mutable form of [`c_slice`].
///
/// # Safety
/// `buf` must be writable for `size` bytes, or `size` must be zero.
unsafe fn c_slice_mut<'a>(buf: *mut u8, size: size_t) -> &'a mut [u8] {
    if size == 0 {
        &mut []
    } else {
        core::slice::from_raw_parts_mut(buf, size)
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_crc32(buf: *const u8, size: size_t, crc: u32) -> u32 {
    xz_core::check::crc32_fast::crc32(c_slice(buf, size), crc)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_crc64(buf: *const u8, size: size_t, crc: u64) -> u64 {
    xz_core::check::crc64_fast::crc64(c_slice(buf, size), crc)
}

/*********************
 * Container Formats *
 *********************/

/* `lzma/container.h`: easy encoder */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_easy_encoder_memusage(preset: u32) -> u64 {
    xz_core::common::easy_encoder_memusage::lzma_easy_encoder_memusage(preset)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_easy_decoder_memusage(preset: u32) -> u64 {
    xz_core::common::easy_decoder_memusage::lzma_easy_decoder_memusage(preset)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_easy_encoder(
    strm: *mut lzma_stream,
    preset: u32,
    check: lzma_check,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::easy_encoder::lzma_easy_encoder(strm, preset, check)
}

/// C looks at the preset before it looks at the buffers.
#[cold]
unsafe fn easy_buffer_encode_null(preset: u32) -> lzma_ret {
    let mut options: lzma_options_lzma = core::mem::zeroed();
    if xz_core::lzma::lzma_encoder_presets::lzma_lzma_preset(&mut options, preset) != 0 {
        return LZMA_OPTIONS_ERROR;
    }
    LZMA_PROG_ERROR
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_easy_buffer_encode(
    preset: u32,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    let Some(input) = c_input(input, in_size) else {
        return easy_buffer_encode_null(preset);
    };
    let Some(out) = NonNull::new(out) else {
        return easy_buffer_encode_null(preset);
    };
    if out_pos.is_null() {
        return easy_buffer_encode_null(preset);
    }
    xz_core::common::easy_buffer_encoder::lzma_easy_buffer_encode(
        preset,
        check,
        normalize_c_allocator(allocator).cast(),
        input,
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

/* `lzma/container.h`: stream encoder / decoder */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_encoder(
    strm: *mut lzma_stream,
    filters: *const lzma_filter,
    check: lzma_check,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C rejects NULL from inside the init function that lzma_next_strm_init calls
    // once the stream is initialised.
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return strm_init_failed(strm);
    };
    xz_core::common::stream_encoder::lzma_stream_encoder(strm, filters, check)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_decoder(
    strm: *mut lzma_stream,
    memlimit: u64,
    flags: u32,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::stream_decoder::lzma_stream_decoder(strm, memlimit, flags)
}

/* `lzma/container.h`: auto decoder */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_auto_decoder(
    strm: *mut lzma_stream,
    memlimit: u64,
    flags: u32,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::auto_decoder::lzma_auto_decoder(strm, memlimit, flags)
}

/* `lzma/container.h`: alone encoder / decoder */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_alone_encoder(
    strm: *mut lzma_stream,
    options: *const lzma_options_lzma,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::alone_encoder::lzma_alone_encoder(strm, c_ref(options.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_alone_decoder(strm: *mut lzma_stream, memlimit: u64) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::alone_decoder::lzma_alone_decoder(strm, memlimit)
}

/* `lzma/container.h`: lzip decoder */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_lzip_decoder(
    strm: *mut lzma_stream,
    memlimit: u64,
    flags: u32,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::lzip_decoder::lzma_lzip_decoder(strm, memlimit, flags)
}

/* `lzma/container.h`: stream buffer */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_buffer_bound(uncompressed_size: size_t) -> size_t {
    xz_core::common::stream_buffer_encoder::lzma_stream_buffer_bound(uncompressed_size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_buffer_encode(
    filters: *mut lzma_filter,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    let Some(input) = c_input(input, in_size) else {
        return null_argument();
    };
    let Some(out) = NonNull::new(out) else {
        return null_argument();
    };
    if out_pos.is_null() {
        return null_argument();
    }
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return null_argument();
    };
    xz_core::common::stream_buffer_encoder::lzma_stream_buffer_encode(
        filters,
        check,
        normalize_c_allocator(allocator).cast(),
        input,
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_buffer_decode(
    memlimit: *mut u64,
    flags: u32,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // C rejects this flag before it reads `memlimit`, which it does not test.
    if flags & LZMA_TELL_ANY_CHECK as u32 != 0 {
        return null_argument();
    }
    decode_buffers(
        input,
        in_pos,
        in_size,
        out,
        out_pos,
        out_size,
        |input, in_pos, out, out_pos| {
            xz_core::common::stream_buffer_decoder::lzma_stream_buffer_decode(
                c_mut(memlimit),
                flags,
                normalize_c_allocator(allocator).cast(),
                input,
                in_pos,
                out,
                out_pos,
            )
        },
    )
}

/***********
 * Filters *
 ***********/

/* `lzma/filter.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filter_encoder_is_supported(id: lzma_vli) -> lzma_bool {
    xz_core::common::filter_encoder::lzma_filter_encoder_is_supported(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filter_decoder_is_supported(id: lzma_vli) -> lzma_bool {
    xz_core::common::filter_decoder::lzma_filter_decoder_is_supported(id)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filters_copy(
    src: *const lzma_filter,
    dest: *mut lzma_filter,
    allocator: *const lzma_allocator,
) -> lzma_ret {
    let (Some(src), Some(dest)) = (FilterChain::from_nullable(src), NonNull::new(dest)) else {
        return null_argument();
    };
    xz_core::common::filter_common::lzma_filters_copy(
        src,
        dest,
        normalize_c_allocator(allocator).cast(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_encoder_memusage(filters: *const lzma_filter) -> u64 {
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return u64::MAX;
    };
    xz_core::common::filter_encoder::lzma_raw_encoder_memusage(filters)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_decoder_memusage(filters: *const lzma_filter) -> u64 {
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return u64::MAX;
    };
    xz_core::common::filter_decoder::lzma_raw_decoder_memusage(filters)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_encoder(
    strm: *mut lzma_stream,
    filters: *const lzma_filter,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C rejects NULL from inside the init function that lzma_next_strm_init calls
    // once the stream is initialised.
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return strm_init_failed(strm);
    };
    xz_core::common::filter_encoder::lzma_raw_encoder(strm, filters)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_decoder(
    strm: *mut lzma_stream,
    filters: *const lzma_filter,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C rejects NULL from inside the init function that lzma_next_strm_init calls
    // once the stream is initialised.
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return strm_init_failed(strm);
    };
    xz_core::common::filter_decoder::lzma_raw_decoder(strm, filters)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filters_update(
    strm: *mut lzma_stream,
    filters: *const lzma_filter,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C looks at the stream before it looks at the chain.
    let filters = FilterChain::from_nullable(filters).unwrap_or(FilterChain::EMPTY);
    xz_core::common::filter_encoder::lzma_filters_update(strm, filters)
}

/* `lzma/filter.h`: raw buffer */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_buffer_encode(
    filters: *const lzma_filter,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    let Some(input) = c_input(input, in_size) else {
        return null_argument();
    };
    let Some(out) = NonNull::new(out) else {
        return null_argument();
    };
    if out_pos.is_null() {
        return null_argument();
    }
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return null_argument();
    };
    xz_core::common::filter_buffer_encoder::lzma_raw_buffer_encode(
        filters,
        normalize_c_allocator(allocator).cast(),
        input,
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_raw_buffer_decode(
    filters: *const lzma_filter,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // The other decoders accept NULL for a buffer with nothing left, this does not.
    let (Some(input), Some(out)) = (NonNull::new(input.cast_mut()), NonNull::new(out)) else {
        return null_argument();
    };
    if in_pos.is_null() || out_pos.is_null() {
        return null_argument();
    }
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return null_argument();
    };
    xz_core::common::filter_buffer_decoder::lzma_raw_buffer_decode(
        filters,
        normalize_c_allocator(allocator).cast(),
        InBuf::from_raw(input, in_size),
        c_mut(in_pos),
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

/* `lzma/filter.h`: properties */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_properties_size(
    size: *mut u32,
    filter: *const lzma_filter,
) -> lzma_ret {
    xz_core::common::filter_encoder::lzma_properties_size(c_mut(size), c_ref(filter.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_properties_encode(
    filter: *const lzma_filter,
    props: *mut u8,
) -> lzma_ret {
    // C gives `props` no length; the caller is required to have sized it with
    // lzma_properties_size, so that is what reconstructs the slice here.
    let filter = c_ref(filter.cast());
    let mut props_size: u32 = 0;
    let ret = xz_core::common::filter_encoder::lzma_properties_size(&mut props_size, filter);
    if ret != LZMA_OK {
        return ret;
    }
    xz_core::common::filter_encoder::lzma_properties_encode(
        filter,
        c_slice_mut(props, props_size as size_t),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_properties_decode(
    filter: *mut lzma_filter,
    allocator: *const lzma_allocator,
    props: *const u8,
    props_size: size_t,
) -> lzma_ret {
    xz_core::common::filter_decoder::lzma_properties_decode(
        c_mut(filter.cast()),
        normalize_c_allocator(allocator).cast(),
        c_slice(props, props_size),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_mt_block_size(filters: *const lzma_filter) -> u64 {
    let Some(filters) = FilterChain::from_nullable(filters) else {
        return u64::MAX;
    };
    xz_core::common::filter_encoder::lzma_mt_block_size(filters)
}

/* `lzma/lzma12.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_lzma_preset(
    options: *mut lzma_options_lzma,
    preset: u32,
) -> lzma_bool {
    xz_core::lzma::lzma_encoder_presets::lzma_lzma_preset(c_mut(options.cast()), preset)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_mf_is_supported(mf: lzma_match_finder) -> lzma_bool {
    xz_core::lz::lz_encoder::lzma_mf_is_supported(mf)
}

#[unsafe(no_mangle)]
pub extern "C" fn lzma_mode_is_supported(mode: lzma_mode) -> lzma_bool {
    xz_core::lzma::lzma_encoder::lzma_mode_is_supported(mode)
}

/* `lzma/bcj.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_arm64_encode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::arm64::lzma_bcj_arm64_encode(start_offset, buf, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_arm64_decode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::arm64::lzma_bcj_arm64_decode(start_offset, buf, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_riscv_encode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::riscv::lzma_bcj_riscv_encode(start_offset, buf, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_riscv_decode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::riscv::lzma_bcj_riscv_decode(start_offset, buf, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_x86_encode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::x86::lzma_bcj_x86_encode(start_offset, buf, size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_bcj_x86_decode(
    start_offset: u32,
    buf: *mut u8,
    size: size_t,
) -> size_t {
    xz_core::simple::x86::lzma_bcj_x86_decode(start_offset, buf, size)
}

/*********************
 * Advanced Features *
 *********************/

/* `lzma/stream_flags.h` */

#[unsafe(no_mangle)]
// The four Stream Header/Footer entry points read or write exactly
// LZMA_STREAM_HEADER_SIZE bytes. xz-core states that in the type; at this ABI
// boundary it is the caller's promise, as it is in C.
pub unsafe extern "C" fn lzma_stream_header_encode(
    options: *const lzma_stream_flags,
    out: *mut u8,
) -> lzma_ret {
    xz_core::common::stream_flags_encoder::lzma_stream_header_encode(
        c_ref(options.cast()),
        c_mut(out.cast()),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_footer_encode(
    options: *const lzma_stream_flags,
    out: *mut u8,
) -> lzma_ret {
    xz_core::common::stream_flags_encoder::lzma_stream_footer_encode(
        c_ref(options.cast()),
        c_mut(out.cast()),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_header_decode(
    options: *mut lzma_stream_flags,
    input: *const u8,
) -> lzma_ret {
    xz_core::common::stream_flags_decoder::lzma_stream_header_decode(
        c_mut(options.cast()),
        c_ref(input.cast()),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_footer_decode(
    options: *mut lzma_stream_flags,
    input: *const u8,
) -> lzma_ret {
    xz_core::common::stream_flags_decoder::lzma_stream_footer_decode(
        c_mut(options.cast()),
        c_ref(input.cast()),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_flags_compare(
    a: *const lzma_stream_flags,
    b: *const lzma_stream_flags,
) -> lzma_ret {
    xz_core::common::stream_flags_common::lzma_stream_flags_compare(
        c_ref(a.cast()),
        c_ref(b.cast()),
    )
}

/* `lzma/hardware.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_physmem() -> u64 {
    xz_core::common::hardware_physmem::lzma_physmem()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_cputhreads() -> u32 {
    xz_core::common::hardware_cputhreads::lzma_cputhreads()
}

/* `lzma/index.h`: core index operations */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_buffer_decode(
    i: *mut *mut lzma_index,
    memlimit: *mut u64,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    if i.is_null() {
        return null_argument();
    }
    if memlimit.is_null() || input.is_null() || in_pos.is_null() {
        // C stores this before it rejects the rest, and so does xz-core.
        *i = core::ptr::null_mut();
        return null_argument();
    }
    xz_core::common::index_decoder::lzma_index_buffer_decode(
        c_mut(i.cast()),
        c_mut(memlimit),
        normalize_c_allocator(allocator).cast(),
        core::slice::from_raw_parts(input, in_size),
        c_mut(in_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_uncompressed_size(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_uncompressed_size(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_end(i: *mut lzma_index, allocator: *const lzma_allocator) {
    // C is a no-op on NULL.
    let Some(i) = NonNull::new(i) else {
        return;
    };
    xz_core::common::index::lzma_index_end(i.cast(), normalize_c_allocator(allocator).cast())
}

/* `lzma/block.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_header_size(block: *mut lzma_block) -> lzma_ret {
    xz_core::common::block_header_encoder::lzma_block_header_size(c_mut(block.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_header_encode(
    block: *const lzma_block,
    out: *mut u8,
) -> lzma_ret {
    // C gives `out` no length; the Block Header is header_size bytes.
    let block: &xz_core::types::lzma_block = c_ref(block.cast());
    xz_core::common::block_header_encoder::lzma_block_header_encode(
        block,
        c_slice_mut(out, block.header_size as size_t),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_header_decode(
    block: *mut lzma_block,
    allocator: *const lzma_allocator,
    input: *const u8,
) -> lzma_ret {
    // C gives `input` no length; the Block Header is header_size bytes. The
    // null tests stay here because a C caller can still pass NULL.
    if block.is_null() || input.is_null() {
        return LZMA_PROG_ERROR;
    }
    let block: &mut xz_core::types::lzma_block = c_mut(block.cast());
    let header_size = block.header_size as size_t;
    xz_core::common::block_header_decoder::lzma_block_header_decode(
        block,
        normalize_c_allocator(allocator).cast(),
        c_slice(input, header_size),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_compressed_size(
    block: *mut lzma_block,
    unpadded_size: lzma_vli,
) -> lzma_ret {
    // C validates through lzma_block_unpadded_size, which answers 0 for a NULL
    // block, so a NULL block is LZMA_PROG_ERROR.
    if block.is_null() {
        return LZMA_PROG_ERROR;
    }
    xz_core::common::block_util::lzma_block_compressed_size(c_mut(block.cast()), unpadded_size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_unpadded_size(block: *const lzma_block) -> lzma_vli {
    // C returns 0 for a NULL block; xz-core takes a reference.
    if block.is_null() {
        return 0;
    }
    xz_core::common::block_util::lzma_block_unpadded_size(c_ref(block.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_total_size(block: *const lzma_block) -> lzma_vli {
    // C reads the size through lzma_block_unpadded_size, which answers 0 for a
    // NULL block.
    if block.is_null() {
        return 0;
    }
    xz_core::common::block_util::lzma_block_total_size(c_ref(block.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_encoder(
    strm: *mut lzma_stream,
    block: *mut lzma_block,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C's lzma_block_encoder_init returns LZMA_PROG_ERROR for a NULL block, after
    // lzma_next_strm_init has already initialised the stream.
    let Some(block) = NonNull::new(block) else {
        return strm_init_failed(strm);
    };
    xz_core::common::block_encoder::lzma_block_encoder(strm, block.cast())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_decoder(
    strm: *mut lzma_stream,
    block: *mut lzma_block,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C's lzma_block_decoder_init validates through lzma_block_unpadded_size, which
    // answers 0 for a NULL block, so a NULL block is LZMA_PROG_ERROR. It runs after
    // lzma_next_strm_init has already initialised the stream.
    let Some(block) = NonNull::new(block) else {
        return strm_init_failed(strm);
    };
    xz_core::common::block_decoder::lzma_block_decoder(strm, block.cast())
}

#[unsafe(no_mangle)]
pub extern "C" fn lzma_block_buffer_bound(uncompressed_size: size_t) -> size_t {
    xz_core::common::block_buffer_encoder::lzma_block_buffer_bound(uncompressed_size)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_buffer_encode(
    block: *mut lzma_block,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // C tests `block == NULL` first and returns LZMA_PROG_ERROR.
    if block.is_null() {
        return null_argument();
    }
    let Some(input) = c_input(input, in_size) else {
        return null_argument();
    };
    let Some(out) = NonNull::new(out) else {
        return null_argument();
    };
    if out_pos.is_null() {
        return null_argument();
    }
    xz_core::common::block_buffer_encoder::lzma_block_buffer_encode(
        c_mut(block.cast()),
        normalize_c_allocator(allocator).cast(),
        input,
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_uncomp_encode(
    block: *mut lzma_block,
    input: *const u8,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // Same first-check as lzma_block_buffer_encode: NULL block is LZMA_PROG_ERROR.
    if block.is_null() {
        return null_argument();
    }
    let Some(input) = c_input(input, in_size) else {
        return null_argument();
    };
    let Some(out) = NonNull::new(out) else {
        return null_argument();
    };
    if out_pos.is_null() {
        return null_argument();
    }
    xz_core::common::block_buffer_encoder::lzma_block_uncomp_encode(
        c_mut(block.cast()),
        input,
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_block_buffer_decode(
    block: *mut lzma_block,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // C reaches lzma_block_decoder_init, which rejects a NULL block through
    // lzma_block_unpadded_size. Its own argument checks answer the same value,
    // so testing the block first is not observable.
    if block.is_null() {
        return null_argument();
    }
    decode_buffers(
        input,
        in_pos,
        in_size,
        out,
        out_pos,
        out_size,
        |input, in_pos, out, out_pos| {
            xz_core::common::block_buffer_decoder::lzma_block_buffer_decode(
                c_mut(block.cast()),
                normalize_c_allocator(allocator).cast(),
                input,
                in_pos,
                out,
                out_pos,
            )
        },
    )
}

/* `lzma/index.h`: extended index operations */

#[unsafe(no_mangle)]
pub extern "C" fn lzma_index_memusage(streams: lzma_vli, blocks: lzma_vli) -> u64 {
    xz_core::common::index::lzma_index_memusage(streams, blocks)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_memused(i: *const lzma_index) -> u64 {
    xz_core::common::index::lzma_index_memused(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_init(allocator: *const lzma_allocator) -> *mut lzma_index {
    xz_core::common::index::lzma_index_init(normalize_c_allocator(allocator).cast()).cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_append(
    i: *mut lzma_index,
    allocator: *const lzma_allocator,
    unpadded_size: lzma_vli,
    uncompressed_size: lzma_vli,
) -> lzma_ret {
    if i.is_null() {
        return LZMA_PROG_ERROR;
    }
    xz_core::common::index::lzma_index_append(
        c_mut(i.cast()),
        normalize_c_allocator(allocator).cast(),
        unpadded_size,
        uncompressed_size,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_stream_flags(
    i: *mut lzma_index,
    stream_flags: *const lzma_stream_flags,
) -> lzma_ret {
    if i.is_null() || stream_flags.is_null() {
        return LZMA_PROG_ERROR;
    }
    xz_core::common::index::lzma_index_stream_flags(c_mut(i.cast()), c_ref(stream_flags.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_checks(i: *const lzma_index) -> u32 {
    xz_core::common::index::lzma_index_checks(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_stream_padding(
    i: *mut lzma_index,
    stream_padding: lzma_vli,
) -> lzma_ret {
    if i.is_null() {
        return LZMA_PROG_ERROR;
    }
    xz_core::common::index::lzma_index_stream_padding(c_mut(i.cast()), stream_padding)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_stream_count(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_stream_count(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_block_count(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_block_count(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_size(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_size(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_stream_size(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_stream_size(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_total_size(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_total_size(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_file_size(i: *const lzma_index) -> lzma_vli {
    xz_core::common::index::lzma_index_file_size(c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_iter_init(iter: *mut lzma_index_iter, i: *const lzma_index) {
    xz_core::common::index::lzma_index_iter_init(c_mut(iter.cast()), c_ref(i.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_iter_rewind(iter: *mut lzma_index_iter) {
    xz_core::common::index::lzma_index_iter_rewind(c_mut(iter.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_iter_next(
    iter: *mut lzma_index_iter,
    mode: lzma_index_iter_mode,
) -> lzma_bool {
    xz_core::common::index::lzma_index_iter_next(c_mut(iter.cast()), mode)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_iter_locate(
    iter: *mut lzma_index_iter,
    target: lzma_vli,
) -> lzma_bool {
    xz_core::common::index::lzma_index_iter_locate(c_mut(iter.cast()), target)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_cat(
    dest: *mut lzma_index,
    src: *mut lzma_index,
    allocator: *const lzma_allocator,
) -> lzma_ret {
    if dest.is_null() {
        return LZMA_PROG_ERROR;
    }
    let Some(src) = NonNull::new(src) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::index::lzma_index_cat(
        c_mut(dest.cast()),
        src.cast(),
        normalize_c_allocator(allocator).cast(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_dup(
    i: *const lzma_index,
    allocator: *const lzma_allocator,
) -> *mut lzma_index {
    xz_core::common::index::lzma_index_dup(c_ref(i.cast()), normalize_c_allocator(allocator).cast())
        .cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_encoder(
    strm: *mut lzma_stream,
    i: *const lzma_index,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C's lzma_index_encoder_init returns LZMA_PROG_ERROR for a NULL index, after
    // lzma_next_strm_init has already initialised the stream.
    let Some(i) = NonNull::new(i.cast_mut()) else {
        return strm_init_failed(strm);
    };
    xz_core::common::index_encoder::lzma_index_encoder(strm, i.cast())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_decoder(
    strm: *mut lzma_stream,
    i: *mut *mut lzma_index,
    memlimit: u64,
) -> lzma_ret {
    // C stores `*i = NULL` first when `i` is non-NULL, then rejects a NULL
    // `strm` from lzma_next_strm_init, then rejects a NULL `i` inside
    // lzma_index_decoder_init.
    if !i.is_null() {
        *i = core::ptr::null_mut();
    }
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    let Some(i) = NonNull::new(i) else {
        return strm_init_failed(strm);
    };
    xz_core::common::index_decoder::lzma_index_decoder(strm, i.cast(), memlimit)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_buffer_encode(
    i: *const lzma_index,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    if i.is_null() || out_pos.is_null() {
        return null_argument();
    }
    let Some(out) = NonNull::new(out) else {
        return null_argument();
    };
    xz_core::common::index_encoder::lzma_index_buffer_encode(
        c_ref(i.cast()),
        OutBuf::from_raw(out, out_size),
        c_mut(out_pos),
    )
}

/* `lzma/index_hash.h` */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_hash_init(
    index_hash: *mut lzma_index_hash,
    allocator: *const lzma_allocator,
) -> *mut lzma_index_hash {
    xz_core::common::index_hash::lzma_index_hash_init(
        index_hash.cast(),
        normalize_c_allocator(allocator).cast(),
    )
    .cast()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_hash_end(
    index_hash: *mut lzma_index_hash,
    allocator: *const lzma_allocator,
) {
    // C does not test NULL; lzma_free(NULL) is a no-op.
    let Some(index_hash) = NonNull::new(index_hash) else {
        return;
    };
    xz_core::common::index_hash::lzma_index_hash_end(
        index_hash.cast(),
        normalize_c_allocator(allocator).cast(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_hash_append(
    index_hash: *mut lzma_index_hash,
    unpadded_size: lzma_vli,
    uncompressed_size: lzma_vli,
) -> lzma_ret {
    if index_hash.is_null() {
        return LZMA_PROG_ERROR;
    }
    xz_core::common::index_hash::lzma_index_hash_append(
        c_mut(index_hash.cast()),
        unpadded_size,
        uncompressed_size,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_hash_decode(
    index_hash: *mut lzma_index_hash,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    // C answers this before it looks at the other two pointers, which may be NULL.
    if *c_ref(in_pos) >= in_size {
        return LZMA_BUF_ERROR;
    }
    xz_core::common::index_hash::lzma_index_hash_decode(
        c_mut(index_hash.cast()),
        c_slice(input, in_size),
        c_mut(in_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_index_hash_size(index_hash: *const lzma_index_hash) -> lzma_vli {
    xz_core::common::index_hash::lzma_index_hash_size(c_ref(index_hash.cast()))
}

/* `lzma/filter.h`: filter flags / string conversion */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filter_flags_size(
    size: *mut u32,
    filter: *const lzma_filter,
) -> lzma_ret {
    xz_core::common::filter_flags_encoder::lzma_filter_flags_size(c_mut(size), c_ref(filter.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filter_flags_encode(
    filter: *const lzma_filter,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
) -> lzma_ret {
    xz_core::common::filter_flags_encoder::lzma_filter_flags_encode(
        c_ref(filter.cast()),
        c_slice_mut(out, out_size),
        c_mut(out_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filter_flags_decode(
    filter: *mut lzma_filter,
    allocator: *const lzma_allocator,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    xz_core::common::filter_flags_decoder::lzma_filter_flags_decode(
        c_mut(filter.cast()),
        normalize_c_allocator(allocator).cast(),
        c_slice(input, in_size),
        c_mut(in_pos),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_filters_free(
    filters: *mut lzma_filter,
    allocator: *const lzma_allocator,
) {
    // C does nothing for NULL.
    if let Some(filters) = NonNull::new(filters) {
        xz_core::common::filter_common::lzma_filters_free(
            filters,
            normalize_c_allocator(allocator).cast(),
        );
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_str_to_filters(
    str_: *const c_char,
    error_pos: *mut c_int,
    filters: *mut lzma_filter,
    flags: u32,
    allocator: *const lzma_allocator,
) -> *const c_char {
    if str_.is_null() || filters.is_null() {
        return str_to_filters_null_argument(error_pos);
    }
    xz_core::common::string_conversion::lzma_str_to_filters(
        CStr::from_ptr(str_),
        error_pos.as_mut(),
        c_mut(filters.cast()),
        flags,
        normalize_c_allocator(allocator).cast(),
    )
    .map_or(core::ptr::null(), CStr::as_ptr)
}

/// C sets `error_pos` whenever it gets one.
#[cold]
#[inline(never)]
unsafe fn str_to_filters_null_argument(error_pos: *mut c_int) -> *const c_char {
    if !error_pos.is_null() {
        *error_pos = 0;
    }
    c"Unexpected NULL pointer argument(s) to lzma_str_to_filters()".as_ptr()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_str_from_filters(
    str_: *mut *mut c_char,
    filters: *const lzma_filter,
    flags: u32,
    allocator: *const lzma_allocator,
) -> lzma_ret {
    if str_.is_null() {
        return null_argument();
    }
    let Some(filters) = FilterChain::from_nullable(filters) else {
        *str_ = core::ptr::null_mut();
        return null_argument();
    };
    xz_core::common::string_conversion::lzma_str_from_filters(
        c_mut(str_),
        filters,
        flags,
        normalize_c_allocator(allocator).cast(),
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_str_list_filters(
    str_: *mut *mut c_char,
    filter_id: lzma_vli,
    flags: u32,
    allocator: *const lzma_allocator,
) -> lzma_ret {
    if str_.is_null() {
        return null_argument();
    }
    xz_core::common::string_conversion::lzma_str_list_filters(
        c_mut(str_),
        filter_id,
        flags,
        normalize_c_allocator(allocator).cast(),
    )
}

/* `lzma/container.h`: additional container helpers */

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_microlzma_encoder(
    strm: *mut lzma_stream,
    options: *const lzma_options_lzma,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::microlzma_encoder::lzma_microlzma_encoder(strm, c_ref(options.cast()))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_microlzma_decoder(
    strm: *mut lzma_stream,
    comp_size: u64,
    uncomp_size: u64,
    uncomp_size_is_exact: lzma_bool,
    dict_size: u32,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    xz_core::common::microlzma_decoder::lzma_microlzma_decoder(
        strm,
        comp_size,
        uncomp_size,
        uncomp_size_is_exact,
        dict_size,
    )
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_file_info_decoder(
    strm: *mut lzma_stream,
    i: *mut *mut lzma_index,
    memlimit: u64,
    file_size: u64,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C's lzma_file_info_decoder_init returns LZMA_PROG_ERROR for a NULL dest_index,
    // after lzma_next_strm_init has already initialised the stream.
    let Some(i) = NonNull::new(i) else {
        return strm_init_failed(strm);
    };
    xz_core::common::file_info::lzma_file_info_decoder(strm, i.cast(), memlimit, file_size)
}

/*********************
 * Container Formats *
 *********************/

/* `lzma/container.h`: multithreaded API */

#[cfg(feature = "parallel")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_encoder_mt(
    strm: *mut lzma_stream,
    options: *const lzma_mt,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C's get_options returns LZMA_PROG_ERROR for a NULL options, from inside the init
    // function lzma_next_strm_init calls once the stream is initialised.
    if options.is_null() {
        return strm_init_failed(strm);
    }
    xz_core::common::stream_mt::lzma_stream_encoder_mt(strm, c_ref(options.cast()))
}

#[cfg(feature = "parallel")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_decoder_mt(
    strm: *mut lzma_stream,
    options: *const lzma_mt,
) -> lzma_ret {
    let Some(strm) = c_stream(strm) else {
        return LZMA_PROG_ERROR;
    };
    // C rejects NULL from inside the init function that lzma_next_strm_init calls
    // once the stream is initialised.
    if options.is_null() {
        return strm_init_failed(strm);
    }
    xz_core::common::stream_mt::lzma_stream_decoder_mt(strm, c_ref(options.cast()))
}

#[cfg(feature = "parallel")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn lzma_stream_encoder_mt_memusage(options: *const lzma_mt) -> u64 {
    // C's get_options returns LZMA_PROG_ERROR for NULL, mapped here to UINT64_MAX.
    if options.is_null() {
        return u64::MAX;
    }
    xz_core::common::stream_mt::lzma_stream_encoder_mt_memusage(c_ref(options.cast()))
}
