use crate::common::stream_buffer_encoder::lzma_stream_buffer_encode;
use crate::types::*;
use core::mem::MaybeUninit;
use core::ptr::NonNull;
/// # Safety
/// `out` must be writable from `*out_pos` up to `out_size`.
pub unsafe fn lzma_easy_buffer_encode(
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
    lzma_stream_buffer_encode(
        ::core::ptr::addr_of_mut!(opt_easy.filters) as *mut lzma_filter,
        check,
        allocator,
        input,
        out,
        out_pos,
        out_size,
    )
}
