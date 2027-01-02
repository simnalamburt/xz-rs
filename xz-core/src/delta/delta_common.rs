use crate::common::filter_chain::CoderChain;
use crate::types::*;
/// The two delta coders share one state and differ only in `code`, so each
/// wraps the state in its own type.
pub(crate) trait DeltaCoder: NextCoder + 'static {
    fn wrap(coder: lzma_delta_coder) -> Self;
    fn delta(&mut self) -> &mut lzma_delta_coder;
}
pub(crate) unsafe fn delta_coder_end(coder: &mut lzma_delta_coder, allocator: Allocator<'_>) {
    lzma_next_end(::core::ptr::addr_of_mut!(coder.next), allocator);
}
pub(crate) unsafe fn lzma_delta_coder_init<T: DeltaCoder>(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    let mut wrapper: *mut T = (*next).coder_as::<T>();
    if wrapper.is_null() {
        wrapper = crate::alloc::internal_alloc_object::<T>(allocator);
        if wrapper.is_null() {
            return LZMA_MEM_ERROR;
        }
        (*next).set_coder(wrapper);
        wrapper.write(T::wrap(lzma_delta_coder {
            next: LZMA_NEXT_CODER_INIT,
            distance: 0,
            pos: 0,
            history: [0; LZMA_DELTA_DIST_MAX as usize],
        }));
    }
    let coder: *mut lzma_delta_coder = (*wrapper).delta();
    if lzma_delta_coder_memusage(filters.first().options) == UINT64_MAX {
        return LZMA_OPTIONS_ERROR;
    }
    let opt: *const lzma_options_delta = filters.first().options as *const lzma_options_delta;
    (*coder).distance = (*opt).dist as size_t;
    (*coder).pos = 0;
    core::ptr::write_bytes(
        ::core::ptr::addr_of_mut!((*coder).history) as *mut u8,
        0 as u8,
        256,
    );
    lzma_next_filter_init(
        ::core::ptr::addr_of_mut!((*coder).next),
        allocator,
        filters.rest(),
    )
}
pub(crate) unsafe fn lzma_delta_coder_memusage(options: *const c_void) -> u64 {
    let opt: *const lzma_options_delta = options as *const lzma_options_delta;
    if opt.is_null()
        || (*opt).type_ != LZMA_DELTA_TYPE_BYTE
        || (*opt).dist < LZMA_DELTA_DIST_MIN
        || (*opt).dist > LZMA_DELTA_DIST_MAX
    {
        return UINT64_MAX;
    }
    core::mem::size_of::<lzma_delta_coder>() as u64
}

impl lzma_delta_coder {
    /// The byte `distance` positions before `buffer[i]` for an `i` less than `distance`,
    /// which came in an earlier call.
    #[inline(always)]
    pub(super) fn earlier_byte(&self, i: usize) -> u8 {
        self.history
            [usize::from((self.pos.wrapping_add(i as u8)).wrapping_sub(self.distance as u8))]
    }

    /// Keep the end of the uncompressed `data` for the next call. C does this for every
    /// byte, and then a byte has to wait until the one before is in memory.
    #[inline(always)]
    pub(super) fn remember(&mut self, data: &[u8]) {
        let skipped = data.len().saturating_sub(self.distance as usize);
        let mut pos = self.pos.wrapping_add(skipped as u8);
        for &byte in &data[skipped..] {
            self.history[usize::from(pos)] = byte;
            pos = pos.wrapping_add(1);
        }
        self.pos = pos;
    }

    /// Remember one byte, and get the one `distance` before it.
    #[inline(always)]
    pub(super) fn swap(&mut self, byte: impl FnOnce(u8) -> u8) -> u8 {
        let earlier = self.earlier_byte(0);
        self.history[usize::from(self.pos)] = byte(earlier);
        self.pos = self.pos.wrapping_add(1);
        earlier
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::delta::delta_decoder::decode_buffer;
    use crate::delta::delta_encoder::{copy_and_encode, encode_in_place};

    fn coder(distance: usize) -> lzma_delta_coder {
        lzma_delta_coder {
            next: LZMA_NEXT_CODER_INIT,
            distance: distance as size_t,
            pos: 0,
            history: [0; LZMA_DELTA_DIST_MAX as usize],
        }
    }

    #[test]
    fn pieces_give_the_same_as_the_definition() {
        let mut state = 1u32;
        let data: Vec<u8> = (0..5000)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 24) as u8
            })
            .collect();
        for distance in [1, 2, 3, 4, 6, 7, 8, 16, 100, 255, 256] {
            let encoded: Vec<u8> = (0..data.len())
                .map(|i| data[i].wrapping_sub(if i < distance { 0 } else { data[i - distance] }))
                .collect();
            for piece in [1, 2, 5, 255, 256, 257, 1500, 5000] {
                let mut copied = vec![0; data.len()];
                let mut encoder = coder(distance);
                for (from, to) in data.chunks(piece).zip(copied.chunks_mut(piece)) {
                    copy_and_encode(&mut encoder, from, to);
                }
                assert!(copied == encoded, "distance={distance} piece={piece}");

                let mut in_place = data.clone();
                let mut encoder = coder(distance);
                for part in in_place.chunks_mut(piece) {
                    encode_in_place(&mut encoder, part);
                }
                assert!(in_place == encoded, "distance={distance} piece={piece}");

                let mut decoder = coder(distance);
                for part in in_place.chunks_mut(piece) {
                    decode_buffer(&mut decoder, part);
                }
                assert!(in_place == data, "distance={distance} piece={piece}");
            }
        }
    }
}
