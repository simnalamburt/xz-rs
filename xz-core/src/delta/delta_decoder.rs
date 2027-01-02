use crate::common::filter_chain::CoderChain;
use crate::delta::delta_common::{DeltaCoder, delta_coder_end};
use crate::types::*;
/// Add to every byte the one `DISTANCE` before it. The first `DISTANCE` bytes are done.
/// The last ones stay in registers, which is faster than to read them from `buffer`.
fn add_earlier<const DISTANCE: usize>(buffer: &mut [u8]) {
    let mut last = [0u8; DISTANCE];
    let mut chunks = buffer.chunks_exact_mut(DISTANCE);
    for chunk in &mut chunks {
        for (last, byte) in last.iter_mut().zip(chunk) {
            *last = last.wrapping_add(*byte);
            *byte = *last;
        }
    }
    for (last, byte) in last.iter().zip(chunks.into_remainder()) {
        *byte = byte.wrapping_add(*last);
    }
}
pub(super) fn decode_buffer(coder: &mut lzma_delta_coder, buffer: &mut [u8]) {
    let distance = coder.distance as usize;
    if buffer.len() <= distance || (buffer.len() < 16 && distance > 1) {
        for byte in buffer {
            let before = coder.swap(|before| byte.wrapping_add(before));
            *byte = byte.wrapping_add(before);
        }
        return;
    }
    for (i, byte) in buffer[..distance].iter_mut().enumerate() {
        *byte = byte.wrapping_add(coder.earlier_byte(i));
    }
    match distance {
        1 => add_earlier::<1>(buffer),
        2 => add_earlier::<2>(buffer),
        3 => add_earlier::<3>(buffer),
        4 => add_earlier::<4>(buffer),
        6 => add_earlier::<6>(buffer),
        8 => add_earlier::<8>(buffer),
        _ => {
            for i in distance..buffer.len() {
                buffer[i] = buffer[i].wrapping_add(buffer[i - distance]);
            }
        }
    }
    coder.remember(buffer);
}
unsafe fn delta_decode(
    coder: &mut lzma_delta_coder,
    allocator: Allocator<'_>,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    out: *mut u8,
    out_pos: *mut size_t,
    out_size: size_t,
    action: lzma_action,
) -> lzma_ret {
    let out_start: size_t = *out_pos;
    let ret: lzma_ret = coder.next.code(
        allocator, input, in_pos, in_size, out, out_pos, out_size, action,
    );
    debug_assert!(*out_pos >= out_start);
    let size: size_t = *out_pos - out_start;
    if size > 0 {
        decode_buffer(
            coder,
            core::slice::from_raw_parts_mut(out.add(out_start), size),
        );
    }
    ret
}
pub(crate) unsafe fn lzma_delta_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    lzma_delta_coder_init::<lzma_delta_decoder>(next, allocator, filters)
}
#[repr(transparent)]
pub(crate) struct lzma_delta_decoder(lzma_delta_coder);
impl DeltaCoder for lzma_delta_decoder {
    fn wrap(coder: lzma_delta_coder) -> Self {
        Self(coder)
    }
    fn delta(&mut self) -> &mut lzma_delta_coder {
        &mut self.0
    }
}
impl NextCoder for lzma_delta_decoder {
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
        delta_decode(
            &mut self.0,
            allocator,
            input,
            in_pos,
            in_size,
            out,
            out_pos,
            out_size,
            action,
        )
    }
    unsafe fn end(&mut self, allocator: Allocator<'_>) {
        delta_coder_end(&mut self.0, allocator)
    }
}
pub(crate) unsafe fn lzma_delta_props_decode(
    options: *mut *mut c_void,
    allocator: Allocator<'_>,
    props: *const u8,
    props_size: size_t,
) -> lzma_ret {
    if props_size != 1 {
        return LZMA_OPTIONS_ERROR;
    }
    let opt: *mut lzma_options_delta =
        crate::alloc::internal_alloc_object::<lzma_options_delta>(allocator);
    if opt.is_null() {
        return LZMA_MEM_ERROR;
    }
    (*opt).type_ = LZMA_DELTA_TYPE_BYTE;
    (*opt).dist = u32::from(*props) + 1;
    *options = opt as *mut c_void;
    LZMA_OK
}
