use crate::common::filter_chain::{CoderChain, FilterChain};
use crate::delta::delta_common::{DeltaCoder, delta_coder_end};
use crate::types::*;
#[inline(always)]
pub(super) fn copy_and_encode(coder: &mut lzma_delta_coder, input: &[u8], output: &mut [u8]) {
    debug_assert_eq!(input.len(), output.len());
    let distance = coder.distance as usize;
    if input.len() <= distance {
        for (out, &byte) in output.iter_mut().zip(input) {
            *out = byte.wrapping_sub(coder.swap(|_| byte));
        }
    } else {
        copy_and_encode_long(coder, input, output);
    }
}
/// `copy_and_encode` for more than `distance` bytes.
#[inline(never)]
fn copy_and_encode_long(coder: &mut lzma_delta_coder, input: &[u8], output: &mut [u8]) {
    let distance = coder.distance as usize;
    for (i, (out, byte)) in output.iter_mut().zip(&input[..distance]).enumerate() {
        *out = byte.wrapping_sub(coder.earlier_byte(i));
    }
    for (out, (byte, before)) in output[distance..]
        .iter_mut()
        .zip(input[distance..].iter().zip(input))
    {
        *out = byte.wrapping_sub(*before);
    }
    coder.remember(input);
}
#[inline(always)]
pub(super) fn encode_in_place(coder: &mut lzma_delta_coder, buffer: &mut [u8]) {
    if buffer.len() <= coder.distance as usize {
        for byte in buffer {
            *byte = byte.wrapping_sub(coder.swap(|_| *byte));
        }
    } else {
        encode_in_place_long(coder, buffer);
    }
}
/// `encode_in_place` for more than `distance` bytes.
#[inline(never)]
fn encode_in_place_long(coder: &mut lzma_delta_coder, buffer: &mut [u8]) {
    // In pieces, from a copy: the bytes that were there before are still needed.
    const PIECE: usize = 256;
    let mut copy = [0; PIECE];
    for piece in buffer.chunks_mut(PIECE) {
        let copy = &mut copy[..piece.len()];
        copy.copy_from_slice(piece);
        copy_and_encode(coder, copy, piece);
    }
}
unsafe fn delta_encode(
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
    if coder.next.coder.is_none() {
        debug_assert!(in_size >= *in_pos);
        debug_assert!(out_size >= *out_pos);
        let in_avail: size_t = in_size - *in_pos;
        let out_avail: size_t = out_size - *out_pos;
        let size: size_t = if in_avail < out_avail {
            in_avail
        } else {
            out_avail
        };
        if size > 0 {
            copy_and_encode(
                coder,
                core::slice::from_raw_parts(input.add(*in_pos), size),
                core::slice::from_raw_parts_mut(out.add(*out_pos), size),
            );
        }
        *in_pos += size;
        *out_pos += size;
        if action != LZMA_RUN && *in_pos == in_size {
            LZMA_STREAM_END
        } else {
            LZMA_OK
        }
    } else {
        let out_start: size_t = *out_pos;
        let ret = coder.next.code(
            allocator, input, in_pos, in_size, out, out_pos, out_size, action,
        );
        debug_assert!(*out_pos >= out_start);
        let size_0: size_t = *out_pos - out_start;
        if size_0 > 0 {
            encode_in_place(
                coder,
                core::slice::from_raw_parts_mut(out.add(out_start), size_0),
            );
        }
        ret
    }
}
unsafe fn delta_encoder_update(
    coder: &mut lzma_delta_coder,
    allocator: Allocator<'_>,
    _filters_null: FilterChain<'_>,
    reversed_filters: FilterChain<'_>,
) -> lzma_ret {
    lzma_next_filter_update(
        ::core::ptr::addr_of_mut!(coder.next),
        allocator,
        reversed_filters.rest(),
    )
}
pub(crate) unsafe fn lzma_delta_encoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    lzma_delta_coder_init::<lzma_delta_encoder>(next, allocator, filters)
}
#[repr(transparent)]
pub(crate) struct lzma_delta_encoder(lzma_delta_coder);
impl DeltaCoder for lzma_delta_encoder {
    fn wrap(coder: lzma_delta_coder) -> Self {
        Self(coder)
    }
    fn delta(&mut self) -> &mut lzma_delta_coder {
        &mut self.0
    }
}
impl NextCoder for lzma_delta_encoder {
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
        delta_encode(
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
    fn can_update(&self) -> bool {
        true
    }
    unsafe fn update(
        &mut self,
        allocator: Allocator<'_>,
        filters: FilterChain<'_>,
        reversed_filters: FilterChain<'_>,
    ) -> lzma_ret {
        delta_encoder_update(&mut self.0, allocator, filters, reversed_filters)
    }
}
pub(crate) unsafe fn lzma_delta_props_encode(options: *const c_void, out: *mut u8) -> lzma_ret {
    if lzma_delta_coder_memusage(options) == UINT64_MAX {
        return LZMA_PROG_ERROR;
    }
    let opt: *const lzma_options_delta = options as *const lzma_options_delta;
    debug_assert!((*opt).dist >= LZMA_DELTA_DIST_MIN);
    *out = ((*opt).dist - LZMA_DELTA_DIST_MIN) as u8;
    LZMA_OK
}
