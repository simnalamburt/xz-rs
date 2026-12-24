use crate::buffer::OutBuf;
use crate::common::filter_chain::FilterChain;
use crate::common::stream_buffer_encoder::stream_buffer_encode;
use crate::types::*;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
/// # Safety
/// `allocator` must be NULL or valid.
#[inline(always)]
pub unsafe fn lzma_easy_buffer_encode(
    preset: u32,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: OutBuf<'_>,
    out_pos: &mut size_t,
) -> lzma_ret {
    easy_buffer_encode(
        preset,
        check,
        allocator,
        input,
        out.as_non_null(),
        out_pos,
        out.len(),
    )
}
/// [`lzma_easy_buffer_encode`] with the buffers taken apart, in C's order of
/// arguments, so that the wrapper in xz-sys leaves them where they are.
pub(crate) unsafe fn easy_buffer_encode(
    preset: u32,
    check: lzma_check,
    allocator: *const lzma_allocator,
    input: &[u8],
    out: NonNull<u8>,
    out_pos: &mut size_t,
    out_size: size_t,
) -> lzma_ret {
    // See lzma_easy_encoder for why this is zeroed.
    let mut opt_easy = MaybeUninit::<lzma_options_easy>::zeroed().assume_init();
    if lzma_easy_preset(&mut opt_easy, preset) {
        return LZMA_OPTIONS_ERROR;
    }
    stream_buffer_encode(
        FilterChain::from_ptr(NonNull::from(&opt_easy.filters).cast()),
        check,
        allocator,
        input,
        out,
        out_pos,
        out_size,
    )
}
