#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
use crate::common::common::copy_bytes;
use crate::common::filter_chain::CoderChain;
use crate::lz::lz_decoder::{lzma_lz_decoder_init, lzma_lz_decoder_memusage, lzma_lz_options};
use crate::types::*;
#[cfg(all(target_arch = "x86", target_feature = "sse2"))]
use core::arch::x86::__m128i;
#[cfg(all(target_arch = "x86_64", target_feature = "sse2"))]
use core::arch::x86_64::__m128i;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
use core::hint::select_unpredictable;
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
use core::mem::MaybeUninit;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_lzma1_decoder {
    pub literal: [probability; 12288],
    pub is_match: [[probability; 16]; 12],
    pub is_rep: [probability; 12],
    pub is_rep0: [probability; 12],
    pub is_rep1: [probability; 12],
    pub is_rep2: [probability; 12],
    pub is_rep0_long: [[probability; 16]; 12],
    pub dist_slot: [[probability; 64]; 4],
    pub pos_special: [probability; 114],
    pub pos_align: [probability; 16],
    pub match_len_decoder: lzma_length_decoder,
    pub rep_len_decoder: lzma_length_decoder,
    pub rc: lzma_range_decoder,
    pub state: lzma_lzma_state,
    pub rep0: u32,
    pub rep1: u32,
    pub rep2: u32,
    pub rep3: u32,
    pub pos_mask: u32,
    pub literal_context_bits: u32,
    pub literal_mask: u32,
    pub uncompressed_size: lzma_vli,
    pub allow_eopm: bool,
    /// The next symbol may be the end marker. True from the start when the
    /// uncompressed size is unknown, or with `allow_eopm` once that many bytes have
    /// been written. It is kept here because the input of a call can end in the
    /// middle of the marker.
    pub eopm_is_valid: bool,
    pub sequence: lzma_decoder_seq,
    /// Where in this struct the probabilities of the symbol being decoded are,
    /// in bytes. C keeps the pointer; one saved here would not survive the
    /// `&mut` of the next call.
    pub probs_offset: usize,
    pub symbol: u32,
    pub limit: u32,
    pub offset: u32,
    pub len: u32,
    /// The input that belongs to a symbol whose end has not come yet, and its length.
    /// Only `lzma_decode_careful` leaves something here, with `sequence` at
    /// `SEQ_IS_MATCH`.
    pub tail: [u8; IN_REQUIRED],
    pub tail_len: u32,
    /// The last bytes of the input gave a lot of output each.
    pub is_dense: bool,
}
/// LZMA_IN_REQUIRED from lzma_decoder.c. Decoding one symbol uses at most
/// 22 probability bits and 26 direct bits, which the range coder normalizes
/// out of no more than 20 input bytes.
const IN_REQUIRED: usize = 20;
pub type lzma_decoder_seq = c_uint;
pub const SEQ_COPY: lzma_decoder_seq = 22;
pub const SEQ_REP_LEN_BITTREE: lzma_decoder_seq = 21;
pub const SEQ_REP_LEN_CHOICE2: lzma_decoder_seq = 20;
pub const SEQ_REP_LEN_CHOICE: lzma_decoder_seq = 19;
pub const SEQ_IS_REP2: lzma_decoder_seq = 18;
pub const SEQ_IS_REP1: lzma_decoder_seq = 17;
pub const SEQ_IS_REP0_LONG: lzma_decoder_seq = 16;
pub const SEQ_SHORTREP: lzma_decoder_seq = 15;
pub const SEQ_IS_REP0: lzma_decoder_seq = 14;
pub const SEQ_EOPM: lzma_decoder_seq = 13;
pub const SEQ_ALIGN: lzma_decoder_seq = 12;
pub const SEQ_DIRECT: lzma_decoder_seq = 11;
pub const SEQ_DIST_MODEL: lzma_decoder_seq = 10;
pub const SEQ_DIST_SLOT: lzma_decoder_seq = 9;
pub const SEQ_MATCH_LEN_BITTREE: lzma_decoder_seq = 8;
pub const SEQ_MATCH_LEN_CHOICE2: lzma_decoder_seq = 7;
pub const SEQ_MATCH_LEN_CHOICE: lzma_decoder_seq = 6;
pub const SEQ_IS_REP: lzma_decoder_seq = 5;
pub const SEQ_LITERAL_WRITE: lzma_decoder_seq = 4;
pub const SEQ_LITERAL_MATCHED: lzma_decoder_seq = 3;
pub const SEQ_LITERAL: lzma_decoder_seq = 2;
pub const SEQ_IS_MATCH: lzma_decoder_seq = 1;
pub const SEQ_NORMALIZE: lzma_decoder_seq = 0;
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_range_decoder {
    pub range: u32,
    pub code: u32,
    pub init_bytes_left: u32,
}
#[derive(Copy, Clone)]
#[repr(C)]
pub struct lzma_length_decoder {
    pub choice: probability,
    pub choice2: probability,
    pub low: [[probability; 8]; 16],
    pub mid: [[probability; 8]; 16],
    pub high: [probability; 256],
}
#[inline]
unsafe fn dict_get(dict: *const lzma_dict, distance: u32) -> u8 {
    *(*dict).buf.add(
        (*dict)
            .pos
            .wrapping_sub(distance as size_t)
            .wrapping_sub(1)
            .wrapping_add(if (distance as size_t) < (*dict).pos {
                0
            } else {
                (*dict).size.wrapping_sub(LZ_DICT_REPEAT_MAX as size_t)
            }),
    )
}
#[inline]
unsafe fn dict_get0(dict: *const lzma_dict) -> u8 {
    *(*dict).buf.add((*dict).pos.wrapping_sub(1))
}
/// How full the dictionary is. Until the dictionary wraps this follows from `pos`,
/// so the functions here that move `pos` leave `lzma_dict.full` alone and
/// `lzma_decode` stores it once at the end.
#[inline]
unsafe fn dict_full(dict: *const lzma_dict) -> size_t {
    if (*dict).has_wrapped {
        (*dict).full
    } else {
        (*dict).pos.wrapping_sub(LZ_DICT_INIT_POS as size_t)
    }
}
#[inline]
unsafe fn dict_is_distance_valid(dict: *const lzma_dict, distance: size_t) -> bool {
    dict_full(dict) > distance
}
/// Copy a match of `len` bytes that doesn't overlap what is written.
///
/// With SSE2 this can copy up to 32 bytes more than required (if `len` is 0,
/// still 32 bytes); LZ_DICT_EXTRA in lz_decoder.rs reserves the tail space and its
/// cfg must match the one here. The asserts below turn a cfg that drifted apart
/// into a build failure.
#[inline(always)]
unsafe fn copy_match(from: *const u8, to: *mut u8, len: usize) {
    #[cfg(not(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    )))]
    {
        const _: () = assert!(crate::lz::lz_decoder::LZ_DICT_EXTRA == 0);
        core::ptr::copy_nonoverlapping(from, to, len);
    }
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ))]
    {
        const _: () = assert!(crate::lz::lz_decoder::LZ_DICT_EXTRA == 32);
        // What is copied beyond `len` may not be initialized yet.
        type Vector = core::mem::MaybeUninit<__m128i>;
        let end = to.add(len);
        let (mut from, mut to) = (from, to);
        loop {
            let x0 = from.cast::<Vector>().read_unaligned();
            let x1 = from.add(16).cast::<Vector>().read_unaligned();
            from = from.add(32);
            to.cast::<Vector>().write_unaligned(x0);
            to.add(16).cast::<Vector>().write_unaligned(x1);
            to = to.add(32);
            if to >= end {
                break;
            }
        }
    }
}

/// Copy a match of `len` bytes from `distance` + 1 bytes before `to`, when the
/// match goes on with bytes that it has just written. `len` is at least 1.
#[inline(always)]
unsafe fn copy_overlapping_match(mut from: *const u8, mut to: *mut u8, len: usize, distance: u32) {
    let end = to.add(len);
    // Only the vector code needs it.
    let _ = distance;
    #[cfg(all(
        any(target_arch = "x86", target_arch = "x86_64"),
        target_feature = "sse2"
    ))]
    if len > 16 {
        const _: () = assert!(crate::lz::lz_decoder::LZ_DICT_EXTRA >= 16);
        type Vector = core::mem::MaybeUninit<__m128i>;
        if distance < 16 {
            // The multiple of 1 to 16 that is at least 16. The data repeats at
            // this distance too, once there is this much of it.
            const MULTIPLE: [u8; 16] = [
                16, 16, 18, 16, 20, 18, 21, 16, 18, 20, 22, 24, 26, 28, 30, 16,
            ];
            for _ in 0..16 {
                *to = *from;
                from = from.add(1);
                to = to.add(1);
            }
            from = to.sub(MULTIPLE[distance as usize] as usize);
        }
        loop {
            let x = from.cast::<Vector>().read_unaligned();
            to.cast::<Vector>().write_unaligned(x);
            from = from.add(16);
            to = to.add(16);
            if to >= end {
                return;
            }
        }
    }
    loop {
        *to = *from;
        from = from.add(1);
        to = to.add(1);
        if to == end {
            break;
        }
    }
}

#[inline]
unsafe fn dict_repeat(dict: *mut lzma_dict, distance: u32, len: *mut u32) -> bool {
    let dict_avail: size_t = (*dict).limit.wrapping_sub((*dict).pos);
    let left: u32 = (if dict_avail < *len as size_t {
        dict_avail
    } else {
        *len as size_t
    }) as u32;
    *len = (*len).wrapping_sub(left);
    let mut back: size_t = (*dict).pos.wrapping_sub(distance as size_t).wrapping_sub(1);
    if distance as size_t >= (*dict).pos {
        back = back.wrapping_add((*dict).size.wrapping_sub(LZ_DICT_REPEAT_MAX as size_t));
    }
    let from: *const u8 = (*dict).buf.add(back);
    let to: *mut u8 = (*dict).buf.add((*dict).pos);
    if distance < left {
        copy_overlapping_match(from, to, left as usize, distance);
    } else {
        copy_match(from, to, left as usize);
    }
    (*dict).pos = (*dict).pos.wrapping_add(left as size_t);
    *len != 0
}
#[inline]
unsafe fn dict_put(dict: *mut lzma_dict, byte: u8) {
    *(*dict).buf.add((*dict).pos) = byte;
    (*dict).pos = (*dict).pos.wrapping_add(1);
}
#[inline]
unsafe fn dict_put_safe(dict: *mut lzma_dict, byte: u8) -> bool {
    if (*dict).pos == (*dict).limit {
        return true;
    }
    dict_put(dict, byte);
    false
}
pub const DIST_SLOTS: u32 = 1 << DIST_SLOT_BITS;
#[inline]
unsafe fn rc_read_init(
    rc: *mut lzma_range_decoder,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    while (*rc).init_bytes_left > 0 {
        if *in_pos == in_size {
            return LZMA_OK;
        }
        if (*rc).init_bytes_left == 5 && *input.add(*in_pos) != 0 {
            return LZMA_DATA_ERROR;
        }
        (*rc).code = (*rc).code << 8 | *input.add(*in_pos) as u32;
        *in_pos = (*in_pos).wrapping_add(1);
        (*rc).init_bytes_left = (*rc).init_bytes_left.wrapping_sub(1);
    }
    LZMA_STREAM_END
}
#[inline(always)]
unsafe fn decoder_is_match_row(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    ::core::ptr::addr_of_mut!(
        *(::core::ptr::addr_of_mut!((*coder).is_match) as *mut [probability; 16])
            .add(state as usize)
    ) as *mut probability
}
#[inline(always)]
unsafe fn decoder_is_rep_prob(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    (::core::ptr::addr_of_mut!((*coder).is_rep) as *mut probability).add(state as usize)
}
#[inline(always)]
unsafe fn decoder_is_rep0_prob(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    (::core::ptr::addr_of_mut!((*coder).is_rep0) as *mut probability).add(state as usize)
}
#[inline(always)]
unsafe fn decoder_is_rep1_prob(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    (::core::ptr::addr_of_mut!((*coder).is_rep1) as *mut probability).add(state as usize)
}
#[inline(always)]
unsafe fn decoder_is_rep2_prob(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    (::core::ptr::addr_of_mut!((*coder).is_rep2) as *mut probability).add(state as usize)
}
#[inline(always)]
unsafe fn decoder_is_rep0_long_row(coder: *mut lzma_lzma1_decoder, state: u32) -> *mut probability {
    debug_assert!((state as usize) < STATES as usize);
    ::core::ptr::addr_of_mut!(
        *(::core::ptr::addr_of_mut!((*coder).is_rep0_long) as *mut [probability; 16])
            .add(state as usize)
    ) as *mut probability
}
#[inline(always)]
unsafe fn decoder_dist_slot_row(
    coder: *mut lzma_lzma1_decoder,
    dist_state: u32,
) -> *mut probability {
    debug_assert!((dist_state as usize) < DIST_STATES as usize);
    ::core::ptr::addr_of_mut!(
        *(::core::ptr::addr_of_mut!((*coder).dist_slot) as *mut [probability; 64])
            .add(dist_state as usize)
    ) as *mut probability
}
#[inline(always)]
unsafe fn decoder_pos_align_prob(coder: *mut lzma_lzma1_decoder, index: u32) -> *mut probability {
    debug_assert!((index as usize) < ALIGN_SIZE as usize);
    (::core::ptr::addr_of_mut!((*coder).pos_align) as *mut probability).add(index as usize)
}
#[inline(always)]
unsafe fn length_low_row(
    len_decoder: *mut lzma_length_decoder,
    pos_state: u32,
) -> *mut probability {
    debug_assert!((pos_state as usize) < (1 << LZMA_PB_MAX) as usize);
    ::core::ptr::addr_of_mut!(
        *(::core::ptr::addr_of_mut!((*len_decoder).low) as *mut [probability; 8])
            .add(pos_state as usize)
    ) as *mut probability
}
#[inline(always)]
unsafe fn length_mid_row(
    len_decoder: *mut lzma_length_decoder,
    pos_state: u32,
) -> *mut probability {
    debug_assert!((pos_state as usize) < (1 << LZMA_PB_MAX) as usize);
    ::core::ptr::addr_of_mut!(
        *(::core::ptr::addr_of_mut!((*len_decoder).mid) as *mut [probability; 8])
            .add(pos_state as usize)
    ) as *mut probability
}
#[inline(always)]
unsafe fn length_high_probs(len_decoder: *mut lzma_length_decoder) -> *mut probability {
    ::core::ptr::addr_of_mut!((*len_decoder).high) as *mut probability
}
#[inline(always)]
unsafe fn prob_update_0(prob: *mut probability) {
    *prob = (*prob as u32)
        .wrapping_add(RC_BIT_MODEL_TOTAL.wrapping_sub(*prob as u32) >> RC_MOVE_BITS)
        as probability;
}
#[inline(always)]
unsafe fn prob_update_1(prob: *mut probability) {
    *prob = *prob - (*prob >> RC_MOVE_BITS);
}

macro_rules! rc_normalize {
    ($rc:ident, $rc_in_ptr:ident) => {
        if $rc.range < RC_TOP_VALUE as u32 {
            $rc.range <<= RC_SHIFT_BITS;
            $rc.code = $rc.code << RC_SHIFT_BITS | *$rc_in_ptr as u32;
            $rc_in_ptr = $rc_in_ptr.offset(1);
        }
    };
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree_step {
    ($rc:ident, $prob:expr, $symbol:ident) => {{
        let prob = $prob;
        let rc_bound = ($rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(*prob as u32);
        if $rc.code < rc_bound {
            $rc.range = rc_bound;
            prob_update_0(prob);
            $symbol <<= 1;
        } else {
            $rc.range = $rc.range.wrapping_sub(rc_bound);
            $rc.code = $rc.code.wrapping_sub(rc_bound);
            prob_update_1(prob);
            $symbol = ($symbol << 1).wrapping_add(1);
        }
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree8 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base = $probs_base;
        $symbol = 1;
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        $symbol = $symbol.wrapping_add(($final_add) as u32);
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_matched_literal_step {
    (
        $rc:ident,
        $rc_in_ptr:ident,
        $probs_base:ident,
        $t_match_byte:ident,
        $t_match_bit:ident,
        $t_subcoder_index:ident,
        $t_offset:ident,
        $symbol:ident
    ) => {{
        $t_match_byte <<= 1;
        $t_match_bit = $t_match_byte & $t_offset;
        $t_subcoder_index = $t_offset.wrapping_add($t_match_bit).wrapping_add($symbol);
        rc_normalize!($rc, $rc_in_ptr);
        let prob = $probs_base.add($t_subcoder_index as usize);
        let rc_bound = ($rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(*prob as u32);
        if $rc.code < rc_bound {
            $rc.range = rc_bound;
            prob_update_0(prob);
            $symbol <<= 1;
            $t_offset &= !$t_match_bit;
        } else {
            $rc.range = $rc.range.wrapping_sub(rc_bound);
            $rc.code = $rc.code.wrapping_sub(rc_bound);
            prob_update_1(prob);
            $symbol = ($symbol << 1).wrapping_add(1);
            $t_offset &= $t_match_bit;
        }
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_matched_literal {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $match_byte:expr, $symbol:ident) => {{
        let probs_base = $probs_base;
        let mut t_match_byte = ($match_byte) as u32;
        let mut t_match_bit: u32;
        let mut t_subcoder_index: u32;
        let mut t_offset: u32 = 0x100;
        $symbol = 1;
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
        rc_matched_literal_step!(
            $rc,
            $rc_in_ptr,
            probs_base,
            t_match_byte,
            t_match_bit,
            t_subcoder_index,
            t_offset,
            $symbol
        );
    }};
}

// x86-64 inline assembly variants of the multi-bit range decoder
// operations (range_decoder.h, LZMA_RANGE_DECODER_CONFIG 0x1F0),
// generated from the C asm macros via c2rust and cleaned up. The
// normalization label is 8 and the rc_direct loop label is 9 because
// LLVM can misparse asm labels 0 and 1.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
const RC_BIT_MODEL_OFFSET: i32 =
    ((1u32 << RC_MOVE_BITS) - 1).wrapping_sub(RC_BIT_MODEL_TOTAL) as i32;

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree3 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base = $probs_base;
        $symbol = 1;
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        $symbol = $symbol.wrapping_add(($final_add) as u32);
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree6 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base = $probs_base;
        $symbol = 1;
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        rc_normalize!($rc, $rc_in_ptr);
        rc_bittree_step!($rc, probs_base.add($symbol as usize), $symbol);
        $symbol = $symbol.wrapping_add(($final_add) as u32);
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_bittree3 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob0:e}",
            "mov $2, {symbol:e}",
            "movzwl 4({probs_base}), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 6({probs_base}), {t0:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "add {symbol:e}, {symbol:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb ${last_sbb}, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob0 = out(reg) _,
            prob1 = out(reg) _,
            symbol = out(reg) $symbol,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            last_sbb = const -1i32 - ($final_add),
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_bittree6 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob0:e}",
            "mov $2, {symbol:e}",
            "movzwl 4({probs_base}), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 6({probs_base}), {t0:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "add {symbol:e}, {symbol:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb ${last_sbb}, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob0 = out(reg) _,
            prob1 = out(reg) _,
            symbol = out(reg) $symbol,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            last_sbb = const -1i32 - ($final_add),
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_bittree8 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $final_add:expr, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob0:e}",
            "mov $2, {symbol:e}",
            "movzwl 4({probs_base}), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 6({probs_base}), {t0:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            "movzwl ({probs_base}, {symbol:r}, 4), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob0:e}, {t0:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, ({probs_base}, {t1:r}, 1)",
            "add {symbol:e}, {symbol:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {prob1:e}, {t0:e}",
            "sbb ${last_sbb}, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, ({probs_base}, {t1:r}, 1)",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob0 = out(reg) _,
            prob1 = out(reg) _,
            symbol = out(reg) $symbol,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            last_sbb = const -1i32 - ($final_add),
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree_rev4_step {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:ident, $add:expr, $symbol:ident) => {{
        rc_normalize!($rc, $rc_in_ptr);
        let prob = $probs_base.add($symbol.wrapping_add($add) as usize);
        let rc_bound = ($rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(*prob as u32);
        if $rc.code < rc_bound {
            $rc.range = rc_bound;
            prob_update_0(prob);
        } else {
            $rc.range = $rc.range.wrapping_sub(rc_bound);
            $rc.code = $rc.code.wrapping_sub(rc_bound);
            prob_update_1(prob);
            $symbol = $symbol.wrapping_add($add);
        }
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree_rev4 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $symbol:ident) => {{
        let probs_base = $probs_base;
        $symbol = 0;
        rc_bittree_rev4_step!($rc, $rc_in_ptr, probs_base, 1, $symbol);
        rc_bittree_rev4_step!($rc, $rc_in_ptr, probs_base, 2, $symbol);
        rc_bittree_rev4_step!($rc, $rc_in_ptr, probs_base, 4, $symbol);
        rc_bittree_rev4_step!($rc, $rc_in_ptr, probs_base, 8, $symbol);
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_bittree_rev4 {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob0:e}",
            "xor {symbol:e}, {symbol:e}",
            "movzwl 4({probs_base}), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 6({probs_base}), {t0:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea 1({symbol:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "cmovae {t0:e}, {symbol:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovae {prob0:e}, {t0:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, 2({probs_base})",
            "movzwl 8({probs_base}, {symbol:r}, 2), {prob0:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 12({probs_base}, {symbol:r}, 2), {t0:e}",
            "cmovae {t0:e}, {prob0:e}",
            "lea 2({symbol:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {t0:e}, {symbol:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovae {prob1:e}, {t0:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, 4({probs_base}, {t1:r}, 2)",
            "movzwl 16({probs_base}, {symbol:r}, 2), {prob1:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob0:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 24({probs_base}, {symbol:r}, 2), {t0:e}",
            "cmovae {t0:e}, {prob1:e}",
            "lea 4({symbol:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {t0:e}, {symbol:e}",
            "lea {bit_model_offset}({prob0:r}), {t0:e}",
            "cmovae {prob0:e}, {t0:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob0:e}",
            "mov {prob0:x}, 8({probs_base}, {t1:r}, 2)",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob1:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "lea 8({symbol:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "mov {symbol:e}, {t1:e}",
            "cmovae {t0:e}, {symbol:e}",
            "lea {bit_model_offset}({prob1:r}), {t0:e}",
            "cmovae {prob1:e}, {t0:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob1:e}",
            "mov {prob1:x}, 16({probs_base}, {t1:r}, 2)",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob0 = out(reg) _,
            prob1 = out(reg) _,
            symbol = out(reg) $symbol,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

/// One bit of `rc_matched_literal!`. `$load_next` is what to do for the next bit.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_matched_literal_bit {
    ($load_next:expr) => {
        rc_matched_literal_bit!($load_next, "")
    };
    ($load_next:expr, $log:expr) => {
        concat!(
            "cmp ${top_value}, {range:e}\n",
            "jae 8f\n",
            "shl ${shift_bits}, {code:e}\n",
            "mov ({in_ptr}), {code:l}\n",
            "shl ${shift_bits}, {range:e}\n",
            "inc {in_ptr}\n",
            "8:\n",
            "mov {range:e}, {t0:e}\n",
            "shr ${bit_model_total_bits}, {range:e}\n",
            "imul {prob:e}, {range:e}\n",
            "sub {range:e}, {t0:e}\n",
            "mov {code:e}, {t1:e}\n",
            "movzwl ({probs_base}, {symbol:r}, 4), {next:e}\n",
            "sub {range:e}, {code:e}\n",
            "cmovae {t0:e}, {range:e}\n",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}\n",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}\n",
            "cmovae {t0:e}, {next:e}\n",
            "lea {bit_model_offset}({prob:r}), {t0:e}\n",
            "cmovb {t1:e}, {code:e}\n",
            "cmovae {prob:e}, {t0:e}\n",
            "sbb $-1, {symbol:e}\n",
            "shr ${move_bits}, {t0:e}\n",
            $log,
            "sub {t0:e}, {prob:e}\n",
            "mov {prob:x}, ({probs_base}, {index:r}, 2)\n",
            $load_next,
        )
    };
}

/// Load the probability of the bit that comes after `$bit` bits. In `t1` is what the
/// symbol is when all bits so far were like in the match byte.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_matched_literal_load {
    ($prefix_shift:literal, $bit_shift:literal) => {
        concat!(
            "mov {match_byte:e}, {t1:e}\n",
            "shr $",
            $prefix_shift,
            ", {t1:e}\n",
            "mov {match_byte:e}, {index:e}\n",
            "shl $",
            $bit_shift,
            ", {index:e}\n",
            "and $0x100, {index:e}\n",
            "lea 0x100({index:r}, {t1:r}), {index:e}\n",
            "movzwl ({probs_base}, {index:r}, 2), {prob:e}\n",
            "cmp {t1:e}, {symbol:e}\n",
            "cmovne {next:e}, {prob:e}\n",
            "cmovne {symbol:e}, {index:e}\n",
        )
    };
}

/// `rc_matched_literal` of range_decoder.h computes where the probability of a bit is
/// from the bit before it, and then loads it. All the bits wait for that.
///
/// But as long as the bits are like the ones of the match byte, the match byte alone
/// tells where the probabilities are, and after the first one that differs, this is a
/// normal bit tree. So for each bit this loads the probability for the first case and
/// both for the second case early, and then only has to choose.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_matched_literal {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $match_byte:expr, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        // The highest bit is the one that `symbol` starts with.
        let match_byte: u32 = ($match_byte) as u32 | 0x100;
        core::arch::asm!(
            "mov {match_byte:e}, {index:e}",
            "add {index:e}, {index:e}",
            "and $0x100, {index:e}",
            "add $0x101, {index:e}",
            "movzwl ({probs_base}, {index:r}, 2), {prob:e}",
            "mov $1, {symbol:e}",
            rc_matched_literal_bit!(rc_matched_literal_load!(7, 2)),
            rc_matched_literal_bit!(rc_matched_literal_load!(6, 3)),
            rc_matched_literal_bit!(rc_matched_literal_load!(5, 4)),
            rc_matched_literal_bit!(rc_matched_literal_load!(4, 5)),
            rc_matched_literal_bit!(rc_matched_literal_load!(3, 6)),
            rc_matched_literal_bit!(rc_matched_literal_load!(2, 7)),
            rc_matched_literal_bit!(rc_matched_literal_load!(1, 8)),
            rc_matched_literal_bit!(""),
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob = out(reg) _,
            next = out(reg) _,
            index = out(reg) _,
            symbol = out(reg) $symbol,
            match_byte = in(reg) match_byte,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_bittree_reverse_add {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $dest:ident, $bit_count:expr) => {{
        let probs_base: *mut probability = $probs_base;
        let mut symbol: u32 = 1;
        for shift in 0..$bit_count {
            rc_normalize!($rc, $rc_in_ptr);
            let prob = probs_base.add(symbol as usize);
            let rc_bound = ($rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(*prob as u32);
            if $rc.code < rc_bound {
                $rc.range = rc_bound;
                prob_update_0(prob);
                symbol <<= 1;
            } else {
                $rc.range = $rc.range.wrapping_sub(rc_bound);
                $rc.code = $rc.code.wrapping_sub(rc_bound);
                prob_update_1(prob);
                symbol = (symbol << 1) + 1;
                $dest = $dest.wrapping_add(1 << shift);
            }
        }
    }};
}

/// After the last bit, `rc_bittree_reverse_add!` loads two probabilities that it
/// doesn't use. They can be this many after the start of `pos_special`, which is behind
/// its end, but still in the coder.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
const REVERSE_PROBS_MAX: usize = {
    // From the last distance slot that uses `pos_special`.
    let symbol = DIST_MODEL_END as usize - 1;
    let bit_count = (symbol >> 1) - 1;
    let base = ((2 | symbol & 1) << bit_count) - symbol - 1;
    base + (2 << bit_count)
};
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
const _: () = assert!(
    core::mem::offset_of!(lzma_lzma1_decoder, pos_special)
        + REVERSE_PROBS_MAX * core::mem::size_of::<probability>()
        <= core::mem::size_of::<lzma_lzma1_decoder>()
);

/// The loop of `rc_bit_add_if_1` in lzma_decoder.c. The distance bits it decodes are
/// close to random, so what matters is that it has no branch on them, and that both
/// probabilities that can be next are loaded before it is known which one it is.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_bittree_reverse_add {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $dest:ident, $bit_count:expr) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob:e}",
            "mov $1, {symbol:e}",
            "mov $1, {offset:e}",
            "9:",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "mov {range:e}, {t0:e}",
            "shr ${bit_model_total_bits}, {range:e}",
            "imul {prob:e}, {range:e}",
            "sub {range:e}, {t0:e}",
            "mov {code:e}, {t1:e}",
            // Not used after the last bit, see REVERSE_PROBS_MAX.
            "movzwl ({probs_base}, {symbol:r}, 4), {next:e}",
            "sub {range:e}, {code:e}",
            "cmovae {t0:e}, {range:e}",
            "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}",
            "cmovae {t0:e}, {next:e}",
            "lea {bit_model_offset}({prob:r}), {t0:e}",
            "cmovb {t1:e}, {code:e}",
            "lea ({dest:r}, {offset:r}), {t1:e}",
            "cmovae {prob:e}, {t0:e}",
            "cmovae {t1:e}, {dest:e}",
            "mov {symbol:e}, {t1:e}",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}",
            "sbb $-1, {symbol:e}",
            "shr ${move_bits}, {t0:e}",
            "sub {t0:e}, {prob:e}",
            "mov {prob:x}, ({probs_base}, {t1:r}, 2)",
            "add {offset:e}, {offset:e}",
            "mov {next:e}, {prob:e}",
            "dec {count:e}",
            "jnz 9b",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob = out(reg) _,
            next = out(reg) _,
            symbol = out(reg) _,
            offset = out(reg) _,
            dest = inout(reg) $dest,
            count = inout(reg) $bit_count => _,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
macro_rules! rc_direct {
    ($rc:ident, $rc_in_ptr:ident, $dest:ident, $count:ident) => {{
        loop {
            $dest = ($dest << 1).wrapping_add(1);
            rc_normalize!($rc, $rc_in_ptr);
            $rc.range >>= 1;
            $rc.code = $rc.code.wrapping_sub($rc.range);
            let rc_bound = 0u32.wrapping_sub($rc.code >> 31);
            $dest = $dest.wrapping_add(rc_bound);
            $rc.code = $rc.code.wrapping_add($rc.range & rc_bound);
            $count -= 1;
            if $count == 0 {
                break;
            }
        }
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_direct {
    ($rc:ident, $rc_in_ptr:ident, $dest:ident, $count:ident) => {{
        core::arch::asm!(
            "9:",
            "add {dest:e}, {dest:e}",
            "cmp ${top_value}, {range:e}",
            "jae 8f",
            "shl ${shift_bits}, {code:e}",
            "mov ({in_ptr}), {code:l}",
            "shl ${shift_bits}, {range:e}",
            "inc {in_ptr}",
            "8:",
            "shr $1, {range:e}",
            "mov {code:e}, {t0:e}",
            "sub {range:e}, {code:e}",
            "cmovs {t0:e}, {code:e}",
            "sbb $-1, {dest:e}",
            "dec {count:e}",
            "jnz 9b",
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            dest = inout(reg) $dest,
            count = inout(reg) $count,
            in_ptr = inout(reg) $rc_in_ptr,
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            options(att_syntax),
        );
    }};
}
#[cold]
#[inline(always)]
fn cold_path() {}

/// `unlikely` of the C code, which marks the same three branches.
#[inline(always)]
fn unlikely(condition: bool) -> bool {
    if condition {
        cold_path();
    }
    condition
}

/// rc_if_0 with the rc_update_0 or rc_update_1 that follows it in C. True if the
/// decoded bit is 0.
macro_rules! rc_is_bit_0 {
    ($rc:ident, $rc_in_ptr:ident, $prob:expr) => {{
        rc_normalize!($rc, $rc_in_ptr);
        let prob: *mut probability = $prob;
        let rc_bound = ($rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(*prob as u32);
        if $rc.code < rc_bound {
            $rc.range = rc_bound;
            prob_update_0(prob);
            true
        } else {
            $rc.range = $rc.range.wrapping_sub(rc_bound);
            $rc.code = $rc.code.wrapping_sub(rc_bound);
            prob_update_1(prob);
            false
        }
    }};
}

/// len_decode_fast in lzma_decoder.c.
macro_rules! rc_len {
    ($rc:ident, $rc_in_ptr:ident, $len_decoder:expr, $pos_state:ident, $len:ident) => {{
        let len_decoder: *mut lzma_length_decoder = $len_decoder;
        if rc_is_bit_0!(
            $rc,
            $rc_in_ptr,
            ::core::ptr::addr_of_mut!((*len_decoder).choice)
        ) {
            rc_bittree3!(
                $rc,
                $rc_in_ptr,
                length_low_row(len_decoder, $pos_state),
                -(1_i32 << 3) + 2,
                $len
            );
        } else if rc_is_bit_0!(
            $rc,
            $rc_in_ptr,
            ::core::ptr::addr_of_mut!((*len_decoder).choice2)
        ) {
            rc_bittree3!(
                $rc,
                $rc_in_ptr,
                length_mid_row(len_decoder, $pos_state),
                -(1_i32 << 3) + 2 + (1 << 3),
                $len
            );
        } else {
            rc_bittree8!(
                $rc,
                $rc_in_ptr,
                length_high_probs(len_decoder),
                -(1_i32 << 8) + 2 + (1 << 3) + (1 << 3),
                $len
            );
        }
    }};
}

/// Remember where the probabilities of the next steps of `lzma_decode` are.
#[inline(always)]
unsafe fn set_probs(coder: &mut lzma_lzma1_decoder, probs: *mut probability) {
    let base = (coder as *mut lzma_lzma1_decoder).cast::<u8>();
    coder.probs_offset = probs.cast::<u8>().offset_from(base) as usize;
}

/// The pointer that was given to [`set_probs`].
#[inline(always)]
unsafe fn get_probs(coder: &mut lzma_lzma1_decoder) -> *mut probability {
    let base = (coder as *mut lzma_lzma1_decoder).cast::<u8>();
    base.add(coder.probs_offset).cast()
}

#[inline]
fn state_after_long_rep(state: u32) -> lzma_lzma_state {
    if state < LIT_STATES {
        STATE_LIT_LONGREP as lzma_lzma_state
    } else {
        STATE_NONLIT_REP as lzma_lzma_state
    }
}

/// `rc_normalize!` with a check for the end of the input. False when there is no
/// byte left and one is needed.
#[inline(always)]
unsafe fn rc_normalize_resumable(
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
) -> bool {
    if rc.range < RC_TOP_VALUE as u32 {
        if *rc_in_ptr == rc_in_end {
            return false;
        }
        rc.range <<= RC_SHIFT_BITS;
        rc.code = rc.code << RC_SHIFT_BITS | **rc_in_ptr as u32;
        *rc_in_ptr = rc_in_ptr.add(1);
    }
    true
}

/// Decode one bit after the range decoder was normalized. This has no branch on
/// the bit, because the bits of a bit tree can't be predicted well.
#[inline(always)]
unsafe fn rc_bit(rc: &mut lzma_range_decoder, prob: *mut probability) -> bool {
    let value = *prob as u32;
    let rc_bound = (rc.range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(value);
    let bit = rc.code >= rc_bound;
    rc.code = select_unpredictable(bit, rc.code.wrapping_sub(rc_bound), rc.code);
    rc.range = select_unpredictable(bit, rc.range.wrapping_sub(rc_bound), rc_bound);
    // prob_update_1 takes value / 32 away. prob_update_0 adds
    // (RC_BIT_MODEL_TOTAL - value) / 32, which is the same as taking away the
    // quotient of a negative number, rounded up. Adding 31 before a shift that
    // rounds down does that.
    let dividend = select_unpredictable(bit, value, value.wrapping_sub(RC_BIT_MODEL_TOTAL - 31));
    *prob = value.wrapping_sub(((dividend as i32) >> RC_MOVE_BITS) as u32) as probability;
    bit
}

/// Goes on decoding a bit tree until `symbol` reaches `limit`. False when the
/// input ends first.
///
/// This and [`rc_matched_literal_resumable`] are functions of their own because
/// their few variables fit in registers then. In `lzma_decode`, most of them
/// would be on the stack.
#[inline(never)]
unsafe fn rc_bittree_resumable(
    coder: &mut lzma_lzma1_decoder,
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
    limit: u32,
) -> bool {
    #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
    if limit == 1 << 8 && coder.symbol == 1 && rc_in_end.offset_from_unsigned(*rc_in_ptr) >= 8 {
        // All of a literal is there. Other processors have `rc_bittree8!` with branches, and
        // are faster below.
        let probs = get_probs(coder);
        let mut local_rc = *rc;
        let mut local_ptr = *rc_in_ptr;
        let symbol: u32;
        rc_bittree8!(local_rc, local_ptr, probs, 0, symbol);
        *rc = local_rc;
        *rc_in_ptr = local_ptr;
        coder.symbol = symbol;
        return true;
    }
    rc_bittree_bits(coder, rc, rc_in_ptr, rc_in_end, limit)
}

#[inline(always)]
unsafe fn rc_bittree_bits(
    coder: &mut lzma_lzma1_decoder,
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
    limit: u32,
) -> bool {
    let probs = get_probs(coder);
    let mut local_rc = *rc;
    let mut local_ptr = *rc_in_ptr;
    let mut symbol = coder.symbol;
    let finished = loop {
        if !rc_normalize_resumable(&mut local_rc, &mut local_ptr, rc_in_end) {
            break false;
        }
        let bit = rc_bit(&mut local_rc, probs.add(symbol as usize));
        symbol = (symbol << 1) + bit as u32;
        if symbol >= limit {
            break true;
        }
    };
    *rc = local_rc;
    *rc_in_ptr = local_ptr;
    coder.symbol = symbol;
    finished
}

/// Goes on decoding a literal that comes after a match. False when the input ends
/// first. `len` holds the byte at distance rep0, shifted left by one more than the
/// number of decoded bits.
#[inline(never)]
unsafe fn rc_matched_literal_resumable(
    coder: &mut lzma_lzma1_decoder,
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
) -> bool {
    #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
    if coder.symbol == 1 && rc_in_end.offset_from_unsigned(*rc_in_ptr) >= 8 {
        let probs = get_probs(coder);
        let mut local_rc = *rc;
        let mut local_ptr = *rc_in_ptr;
        let symbol: u32;
        rc_matched_literal!(local_rc, local_ptr, probs, coder.len >> 1, symbol);
        *rc = local_rc;
        *rc_in_ptr = local_ptr;
        coder.symbol = symbol;
        return true;
    }
    rc_matched_literal_bits(coder, rc, rc_in_ptr, rc_in_end)
}

#[inline(always)]
unsafe fn rc_matched_literal_bits(
    coder: &mut lzma_lzma1_decoder,
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
) -> bool {
    let probs = get_probs(coder);
    let mut local_rc = *rc;
    let mut local_ptr = *rc_in_ptr;
    let mut symbol = coder.symbol;
    let mut offset = coder.offset;
    let mut len = coder.len;
    let finished = loop {
        if !rc_normalize_resumable(&mut local_rc, &mut local_ptr, rc_in_end) {
            break false;
        }
        let match_bit = len & offset;
        let prob = probs.add((offset + match_bit + symbol) as usize);
        let bit = rc_bit(&mut local_rc, prob);
        symbol = (symbol << 1) + bit as u32;
        offset &= select_unpredictable(bit, match_bit, !match_bit);
        len <<= 1;
        if symbol >= 1 << 8 {
            break true;
        }
    };
    *rc = local_rc;
    *rc_in_ptr = local_ptr;
    coder.symbol = symbol;
    coder.offset = offset;
    coder.len = len;
    finished
}

/// Why `lzma_decode_fast` returned.
enum FastLoopEnd {
    /// The input or the dictionary is about to run out.
    Limit,
    /// The dictionary is full and `len` bytes of a match are left.
    Copy,
    /// The end marker was decoded.
    EndMarker,
    /// The data is corrupt.
    Corrupt,
}

/// `lzma_dict` with pointers in place of offsets from `buf`. The loop of
/// `lzma_decode_fast` uses the write position all the time and `buf` rarely, so
/// this needs one register less.
struct Window {
    buf: *mut u8,
    pos: *mut u8,
    limit: *mut u8,
    size: size_t,
    full: size_t,
    has_wrapped: bool,
}

impl Window {
    #[inline(always)]
    unsafe fn new(dict: &lzma_dict) -> Self {
        Self {
            buf: dict.buf,
            pos: dict.buf.add(dict.pos),
            limit: dict.buf.add(dict.limit),
            size: dict.size,
            full: dict.full,
            has_wrapped: dict.has_wrapped,
        }
    }

    #[inline(always)]
    unsafe fn offset(&self) -> size_t {
        self.pos.offset_from(self.buf) as size_t
    }

    /// dict_is_distance_valid in lz_decoder.h.
    #[inline(always)]
    unsafe fn is_distance_valid(&self, distance: u32) -> bool {
        let full = if self.has_wrapped {
            self.full
        } else {
            self.offset().wrapping_sub(LZ_DICT_INIT_POS as size_t)
        };
        full > distance as size_t
    }

    /// The byte that dict_get in lz_decoder.h returns.
    #[inline(always)]
    unsafe fn at_distance(&self, distance: u32) -> *mut u8 {
        let mut back = self.pos.wrapping_sub(distance as usize + 1);
        if distance as size_t >= self.offset() {
            back = back.wrapping_add((self.size - LZ_DICT_REPEAT_MAX as size_t) as usize);
        }
        back
    }

    #[inline(always)]
    unsafe fn put(&mut self, byte: u8) {
        *self.pos = byte;
        self.pos = self.pos.add(1);
    }

    /// dict_repeat in lz_decoder.h.
    #[inline(always)]
    unsafe fn repeat(&mut self, distance: u32, len: &mut u32) -> bool {
        let avail = self.limit.offset_from(self.pos) as size_t;
        let left = avail.min(*len as size_t) as u32;
        *len -= left;
        let from: *const u8 = self.at_distance(distance);
        if distance < left {
            copy_overlapping_match(from, self.pos, left as usize, distance);
        } else {
            copy_match(from, self.pos, left as usize);
        }
        self.pos = self.pos.add(left as usize);
        *len != 0
    }
}

/// The non-resumable mode of the C decoder loop. It decodes whole symbols while
/// there is enough input for any symbol and room in the dictionary.
///
/// C has this loop in the same function as the resumable mode. LLVM then keeps the
/// variables that only the resumable mode needs between symbols (`probs`, `symbol`,
/// `limit` and `offset`) alive in this loop too, and spills registers to do so.
///
/// Nothing here compares `rc_in_ptr` to the end of the input within a symbol. See
/// `rc_in_fast_end` in `lzma_decode` for why that is sound.
#[inline(never)]
unsafe fn lzma_decode_fast(
    coder: *mut lzma_lzma1_decoder,
    dictptr: &mut lzma_dict,
    rc_ref: &mut lzma_range_decoder,
    rc_in_ptr_ref: &mut *const u8,
    rc_in_fast_end: *const u8,
    last_symbol_pos: &mut size_t,
) -> FastLoopEnd {
    let mut window = Window::new(dictptr);
    let mut symbol_pos: *mut u8 = window.pos;
    // Functions start at multiples of 16 bytes only, and where in a cache line the
    // loop below starts makes a difference of up to 1%.
    #[cfg(target_arch = "x86_64")]
    core::arch::asm!(".p2align 6", options(nomem, nostack, preserves_flags));
    let mut rc: lzma_range_decoder = *rc_ref;
    let mut rc_in_ptr: *const u8 = *rc_in_ptr_ref;
    let mut state: u32 = (*coder).state as u32;
    let mut rep0: u32 = (*coder).rep0;
    let mut rep1: u32 = (*coder).rep1;
    let mut rep2: u32 = (*coder).rep2;
    let mut rep3: u32 = (*coder).rep3;
    let mut len: u32 = (*coder).len;
    let pos_mask: u32 = (*coder).pos_mask;
    let literal_mask: u32 = (*coder).literal_mask;
    let literal_context_bits: u32 = (*coder).literal_context_bits;
    let literal_probs: *mut probability =
        ::core::ptr::addr_of_mut!((*coder).literal) as *mut probability;
    let literal_probs_at = |window: &Window| {
        let context = ((window.offset() << 8).wrapping_add(*window.pos.sub(1) as size_t)
            & literal_mask as size_t)
            << literal_context_bits;
        literal_probs.add((3_usize).wrapping_mul(context))
    };
    let end: FastLoopEnd = loop {
        if unlikely(rc_in_ptr >= rc_in_fast_end || window.pos == window.limit) {
            break FastLoopEnd::Limit;
        }
        symbol_pos = window.pos;
        // LLVM would replace `pos` with two or three variables that change
        // together and then not have enough registers. It can't do that with a
        // value that comes out of an `asm!`, even an empty one.
        #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
        core::arch::asm!(
            "/* {0} */",
            inout(reg) window.pos,
            options(pure, nomem, nostack, preserves_flags),
        );
        let pos_state: u32 = (window.offset() as u32) & pos_mask;
        let mut symbol: u32;
        // Whether a literal or a match follows is hard to predict. This takes several
        // steps, so do it before that is known, when the processor waits for the range
        // decoder anyway. The empty `asm!` keeps LLVM from moving it into the branch.
        #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
        let probs: *mut probability = {
            let mut probs = literal_probs_at(&window);
            core::arch::asm!(
                "/* {0} */",
                inout(reg) probs,
                options(pure, nomem, nostack, preserves_flags),
            );
            probs
        };
        if rc_is_bit_0!(
            rc,
            rc_in_ptr,
            decoder_is_match_row(coder, state).add(pos_state as usize)
        ) {
            #[cfg(not(all(target_arch = "x86_64", target_pointer_width = "64")))]
            let probs: *mut probability = literal_probs_at(&window);
            if state < LIT_STATES {
                state = if state <= STATE_SHORTREP_LIT_LIT {
                    STATE_LIT_LIT
                } else {
                    state.wrapping_sub(3)
                };
                rc_bittree8!(rc, rc_in_ptr, probs, 0, symbol);
            } else {
                state = if state <= STATE_LIT_SHORTREP {
                    state.wrapping_sub(3)
                } else {
                    state.wrapping_sub(6)
                };
                rc_matched_literal!(rc, rc_in_ptr, probs, *window.at_distance(rep0), symbol);
            }
            window.put(symbol as u8);
            continue;
        }
        if rc_is_bit_0!(rc, rc_in_ptr, decoder_is_rep_prob(coder, state)) {
            state = if state < LIT_STATES {
                STATE_LIT_MATCH
            } else {
                STATE_NONLIT_MATCH
            };
            rep3 = rep2;
            rep2 = rep1;
            rep1 = rep0;
            rc_len!(
                rc,
                rc_in_ptr,
                ::core::ptr::addr_of_mut!((*coder).match_len_decoder),
                pos_state,
                len
            );
            let dist_state: u32 = if len < DIST_STATES + MATCH_LEN_MIN {
                len.wrapping_sub(MATCH_LEN_MIN)
            } else {
                DIST_STATES - 1
            };
            rc_bittree6!(
                rc,
                rc_in_ptr,
                decoder_dist_slot_row(coder, dist_state),
                -(1_i32 << 6),
                symbol
            );
            if symbol < DIST_MODEL_START {
                rep0 = symbol;
            } else {
                let mut limit: u32 = (symbol >> 1).wrapping_sub(1);
                rep0 = (2u32).wrapping_add(symbol & 1);
                if symbol < DIST_MODEL_END {
                    rep0 <<= limit;
                    let probs: *mut probability = (::core::ptr::addr_of_mut!((*coder).pos_special)
                        as *mut probability)
                        .offset(rep0 as isize)
                        .offset(-(symbol as isize))
                        .offset(-1);
                    rc_bittree_reverse_add!(rc, rc_in_ptr, probs, rep0, limit);
                } else {
                    limit = limit.wrapping_sub(ALIGN_BITS);
                    rc_direct!(rc, rc_in_ptr, rep0, limit);
                    rep0 <<= ALIGN_BITS;
                    // Only the lowest four bits of the distance are missing. With
                    // a big dictionary the match is likely not in a cache, so
                    // start to load it already.
                    #[cfg(target_arch = "x86_64")]
                    _mm_prefetch::<_MM_HINT_T0>(window.pos.wrapping_sub(rep0 as usize).cast());
                    rc_bittree_rev4!(
                        rc,
                        rc_in_ptr,
                        ::core::ptr::addr_of_mut!((*coder).pos_align) as *mut probability,
                        symbol
                    );
                    rep0 = rep0.wrapping_add(symbol);
                    if rep0 == UINT32_MAX {
                        break FastLoopEnd::EndMarker;
                    }
                }
            }
            if unlikely(!window.is_distance_valid(rep0)) {
                break FastLoopEnd::Corrupt;
            }
        } else {
            if unlikely(!window.is_distance_valid(0)) {
                break FastLoopEnd::Corrupt;
            }
            if rc_is_bit_0!(rc, rc_in_ptr, decoder_is_rep0_prob(coder, state)) {
                if rc_is_bit_0!(
                    rc,
                    rc_in_ptr,
                    decoder_is_rep0_long_row(coder, state).add(pos_state as usize)
                ) {
                    state = if state < LIT_STATES {
                        STATE_LIT_SHORTREP
                    } else {
                        STATE_NONLIT_REP
                    };
                    window.put(*window.at_distance(rep0));
                    continue;
                }
            } else if rc_is_bit_0!(rc, rc_in_ptr, decoder_is_rep1_prob(coder, state)) {
                (rep0, rep1) = (rep1, rep0);
            } else if rc_is_bit_0!(rc, rc_in_ptr, decoder_is_rep2_prob(coder, state)) {
                (rep0, rep1, rep2) = (rep2, rep0, rep1);
            } else {
                (rep0, rep1, rep2, rep3) = (rep3, rep0, rep1, rep2);
            }
            state = if state < LIT_STATES {
                STATE_LIT_LONGREP
            } else {
                STATE_NONLIT_REP
            };
            rc_len!(
                rc,
                rc_in_ptr,
                ::core::ptr::addr_of_mut!((*coder).rep_len_decoder),
                pos_state,
                len
            );
        }
        if window.repeat(rep0, &mut len) {
            break FastLoopEnd::Copy;
        }
    };
    dictptr.pos = window.offset();
    *last_symbol_pos = symbol_pos.offset_from(window.buf) as size_t;
    *rc_ref = rc;
    *rc_in_ptr_ref = rc_in_ptr;
    (*coder).state = state as lzma_lzma_state;
    (*coder).rep0 = rep0;
    (*coder).rep1 = rep1;
    (*coder).rep2 = rep2;
    (*coder).rep3 = rep3;
    (*coder).len = len;
    end
}

/// What `lzma_decode_careful` has changed for the symbol that it is decoding. When the
/// input ends within the symbol, it puts back the old values.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
struct UndoLog {
    /// Pairs of an index and the value that was there, eight for each part of a symbol.
    entries: [[MaybeUninit<[u16; 2]>; 8]; UndoLog::PARTS],
    bases: [MaybeUninit<*mut probability>; UndoLog::PARTS],
    lens: [MaybeUninit<usize>; UndoLog::PARTS],
    parts: usize,
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
impl UndoLog {
    /// The bits that are not in a tree, the length, the slot of the distance, and the
    /// rest of the distance.
    const PARTS: usize = 4;

    #[inline(always)]
    fn new() -> Self {
        Self {
            entries: [[MaybeUninit::uninit(); 8]; Self::PARTS],
            bases: [MaybeUninit::uninit(); Self::PARTS],
            lens: [MaybeUninit::uninit(); Self::PARTS],
            parts: 0,
        }
    }

    /// Room for `len` probabilities that come after `base`.
    #[inline(always)]
    fn part(&mut self, base: *mut probability, len: usize) -> *mut [u16; 2] {
        let part = self.parts;
        self.bases[part].write(base);
        self.lens[part].write(len);
        self.parts = part + 1;
        self.entries[part].as_mut_ptr().cast()
    }

    #[inline(never)]
    unsafe fn undo(&mut self) {
        for part in 0..self.parts {
            let base = self.bases[part].assume_init();
            for entry in &self.entries[part][..self.lens[part].assume_init()] {
                let [index, old] = entry.assume_init();
                *base.add(index as usize) = old;
            }
        }
    }
}

/// One bit of `rc_logged_tree!`. `$log` is where in the log it goes.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_logged_tree_bit {
    ($log:literal, $load_next:expr, $choose_next:expr) => {
        concat!(
            "cmp ${top_value}, {range:e}\n",
            "jae 8f\n",
            "shl ${shift_bits}, {code:e}\n",
            "mov ({in_ptr}), {code:l}\n",
            "shl ${shift_bits}, {range:e}\n",
            "inc {in_ptr}\n",
            "8:\n",
            "mov {range:e}, {t0:e}\n",
            "shr ${bit_model_total_bits}, {range:e}\n",
            "mov {symbol:x}, ",
            $log,
            "*4({log})\n",
            "imul {prob:e}, {range:e}\n",
            "mov {prob:x}, ",
            $log,
            "*4+2({log})\n",
            "sub {range:e}, {t0:e}\n",
            "mov {code:e}, {t1:e}\n",
            $load_next,
            "sub {range:e}, {code:e}\n",
            "cmovae {t0:e}, {range:e}\n",
            $choose_next,
            "lea {bit_model_offset}({prob:r}), {t0:e}\n",
            "cmovb {t1:e}, {code:e}\n",
            "mov {symbol:e}, {t1:e}\n",
            "cmovae {prob:e}, {t0:e}\n",
            "lea ({symbol:r}, {symbol:r}), {symbol:e}\n",
            "sbb $-1, {symbol:e}\n",
            "shr ${move_bits}, {t0:e}\n",
            "sub {t0:e}, {prob:e}\n",
            "mov {prob:x}, ({probs_base}, {t1:r}, 2)\n",
        )
    };
    ($log:literal) => {
        concat!(
            rc_logged_tree_bit!(
                $log,
                "movzwl ({probs_base}, {symbol:r}, 4), {next:e}\n",
                "movzwl 2({probs_base}, {symbol:r}, 4), {t0:e}\ncmovae {t0:e}, {next:e}\n"
            ),
            "mov {next:e}, {prob:e}\n",
        )
    };
}

/// A bit tree like `rc_bittree8!`, but it keeps the old probabilities.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_logged_tree {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $undo:ident, $symbol:ident, $len:literal, [$($bit:literal)*], $last:literal) => {{
        let probs_base: *mut probability = $probs_base;
        core::arch::asm!(
            "movzwl 2({probs_base}), {prob:e}",
            "mov $1, {symbol:e}",
            $(rc_logged_tree_bit!($bit),)*
            rc_logged_tree_bit!($last, "", ""),
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob = out(reg) _,
            next = out(reg) _,
            symbol = out(reg) $symbol,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            log = in(reg) $undo.part(probs_base, $len),
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_matched_literal_log {
    ($log:literal) => {
        concat!(
            "mov {index:x}, ",
            $log,
            "*4({log})\n",
            "mov {prob:x}, ",
            $log,
            "*4+2({log})\n",
        )
    };
}

/// `rc_matched_literal!`, but it keeps the old probabilities.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
macro_rules! rc_logged_matched_literal {
    ($rc:ident, $rc_in_ptr:ident, $probs_base:expr, $match_byte:expr, $undo:ident, $symbol:ident) => {{
        let probs_base: *mut probability = $probs_base;
        let match_byte: u32 = ($match_byte) as u32 | 0x100;
        core::arch::asm!(
            "mov {match_byte:e}, {index:e}",
            "add {index:e}, {index:e}",
            "and $0x100, {index:e}",
            "add $0x101, {index:e}",
            "movzwl ({probs_base}, {index:r}, 2), {prob:e}",
            "mov $1, {symbol:e}",
            rc_matched_literal_bit!(rc_matched_literal_load!(7, 2), rc_matched_literal_log!("0")),
            rc_matched_literal_bit!(rc_matched_literal_load!(6, 3), rc_matched_literal_log!("1")),
            rc_matched_literal_bit!(rc_matched_literal_load!(5, 4), rc_matched_literal_log!("2")),
            rc_matched_literal_bit!(rc_matched_literal_load!(4, 5), rc_matched_literal_log!("3")),
            rc_matched_literal_bit!(rc_matched_literal_load!(3, 6), rc_matched_literal_log!("4")),
            rc_matched_literal_bit!(rc_matched_literal_load!(2, 7), rc_matched_literal_log!("5")),
            rc_matched_literal_bit!(rc_matched_literal_load!(1, 8), rc_matched_literal_log!("6")),
            rc_matched_literal_bit!("", rc_matched_literal_log!("7")),
            range = inout(reg) $rc.range,
            code = inout(reg) $rc.code,
            t0 = out(reg) _,
            t1 = out(reg) _,
            prob = out(reg) _,
            next = out(reg) _,
            index = out(reg) _,
            symbol = out(reg) $symbol,
            match_byte = in(reg) match_byte,
            in_ptr = inout(reg) $rc_in_ptr,
            probs_base = in(reg) probs_base,
            log = in(reg) $undo.part(probs_base, 8),
            top_value = const RC_TOP_VALUE,
            shift_bits = const RC_SHIFT_BITS,
            bit_model_total_bits = const RC_BIT_MODEL_TOTAL_BITS,
            bit_model_offset = const RC_BIT_MODEL_OFFSET,
            move_bits = const RC_MOVE_BITS,
            options(att_syntax),
        );
    }};
}

/// With more output than this for each byte of the input, there are several symbols in a
/// byte. Then nearly all bits are as expected, and it is best to have a branch on them.
const DENSE_OUTPUT: size_t = 1000;

/// Until there is this much output, use `decode_with_branches`. For a file that is new to the
/// processor, `lzma_decode_careful` would be faster, but there is no way to know. In a larger
/// file, there is too much to learn.
const EARLY_OUTPUT: size_t = 2048;

/// `lzma_decode_fast` for the last bytes of the input. It decodes a symbol in the same
/// way, without looking for the end of the input after every bit. When the symbol turns
/// out to end behind `rc_in_end`, it takes the symbol back. Everything is then as it was
/// before that symbol, and the resumable code can decode the part of it that is there.
///
/// At least 20 bytes behind `rc_in_end` have to be readable.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
#[inline(never)]
unsafe fn lzma_decode_careful(
    coder: *mut lzma_lzma1_decoder,
    dictptr: &mut lzma_dict,
    rc_ref: &mut lzma_range_decoder,
    rc_in_ptr_ref: &mut *const u8,
    rc_in_end: *const u8,
    rc_in_enough: *const u8,
) -> FastLoopEnd {
    let mut window = Window::new(dictptr);
    let mut rc: lzma_range_decoder = *rc_ref;
    let mut rc_in_ptr: *const u8 = *rc_in_ptr_ref;
    let mut state: u32 = (*coder).state as u32;
    let mut rep0: u32 = (*coder).rep0;
    let mut rep1: u32 = (*coder).rep1;
    let mut rep2: u32 = (*coder).rep2;
    let mut rep3: u32 = (*coder).rep3;
    let mut len: u32 = (*coder).len;
    let mut undo = UndoLog::new();
    let probs_start = coder.cast::<probability>();
    let end: FastLoopEnd = loop {
        *rc_ref = rc;
        *rc_in_ptr_ref = rc_in_ptr;
        if window.pos == window.limit || rc_in_ptr >= rc_in_enough {
            break FastLoopEnd::Limit;
        }
        undo.parts = 0;
        // Take back what this symbol has changed.
        macro_rules! stop_if_too_long {
            () => {
                if rc_in_ptr > rc_in_end {
                    undo.undo();
                    break FastLoopEnd::Limit;
                }
            };
        }
        let flags = undo.part(probs_start, 0);
        let mut flag_count = 0;
        macro_rules! is_bit_0 {
            ($prob:expr) => {{
                let prob: *mut probability = $prob;
                let index = prob.offset_from_unsigned(probs_start) as u16;
                flags.add(flag_count).write([index, *prob]);
                flag_count += 1;
                undo.lens[0].write(flag_count);
                rc_is_bit_0!(rc, rc_in_ptr, prob)
            }};
        }
        macro_rules! tree {
            ($bits:literal, $probs:ident, [$($log:literal)*], $last:literal) => {
                {
                    let symbol: u32;
                    rc_logged_tree!(rc, rc_in_ptr, $probs, undo, symbol, $bits, [$($log)*], $last);
                    symbol
                }
            };
        }
        let pos_state: u32 = (window.offset() as u32) & (*coder).pos_mask;
        let mut symbol: u32;
        if is_bit_0!(decoder_is_match_row(coder, state).add(pos_state as usize)) {
            let context = ((window.offset() << 8).wrapping_add(*window.pos.sub(1) as size_t)
                & (*coder).literal_mask as size_t)
                << (*coder).literal_context_bits;
            let probs = (::core::ptr::addr_of_mut!((*coder).literal) as *mut probability)
                .add((3_usize).wrapping_mul(context));
            if state < LIT_STATES {
                symbol = tree!(8, probs, ["0" "1" "2" "3" "4" "5" "6"], "7");
                stop_if_too_long!();
                state = if state <= STATE_SHORTREP_LIT_LIT {
                    STATE_LIT_LIT
                } else {
                    state.wrapping_sub(3)
                };
            } else {
                let match_byte = *window.at_distance(rep0);
                rc_logged_matched_literal!(rc, rc_in_ptr, probs, match_byte, undo, symbol);
                stop_if_too_long!();
                state = if state <= STATE_LIT_SHORTREP {
                    state.wrapping_sub(3)
                } else {
                    state.wrapping_sub(6)
                };
            }
            window.put(symbol as u8);
            continue;
        }
        macro_rules! length {
            ($len_decoder:expr) => {{
                let len_decoder: *mut lzma_length_decoder = $len_decoder;
                if is_bit_0!(::core::ptr::addr_of_mut!((*len_decoder).choice)) {
                    let probs = length_low_row(len_decoder, pos_state);
                    symbol = tree!(3, probs, ["0" "1"], "2");
                    symbol - LEN_LOW_SYMBOLS + MATCH_LEN_MIN
                } else if is_bit_0!(::core::ptr::addr_of_mut!((*len_decoder).choice2)) {
                    let probs = length_mid_row(len_decoder, pos_state);
                    symbol = tree!(3, probs, ["0" "1"], "2");
                    symbol - LEN_MID_SYMBOLS + MATCH_LEN_MIN + LEN_LOW_SYMBOLS
                } else {
                    let probs = length_high_probs(len_decoder);
                    symbol = tree!(8, probs, ["0" "1" "2" "3" "4" "5" "6"], "7");
                    symbol - LEN_HIGH_SYMBOLS + MATCH_LEN_MIN + LEN_LOW_SYMBOLS + LEN_MID_SYMBOLS
                }
            }};
        }
        if is_bit_0!(decoder_is_rep_prob(coder, state)) {
            let match_len = length!(::core::ptr::addr_of_mut!((*coder).match_len_decoder));
            let dist_state = (match_len - MATCH_LEN_MIN).min(DIST_STATES - 1);
            let probs = decoder_dist_slot_row(coder, dist_state);
            symbol = tree!(6, probs, ["0" "1" "2" "3" "4"], "5");
            let slot = symbol - DIST_SLOTS;
            let mut distance = slot;
            if slot >= DIST_MODEL_START {
                let mut limit: u32 = (slot >> 1) - 1;
                distance = 2 + (slot & 1);
                let reversed;
                let probs;
                if slot < DIST_MODEL_END {
                    distance <<= limit;
                    reversed = false;
                    probs = (::core::ptr::addr_of_mut!((*coder).pos_special) as *mut probability)
                        .offset(distance as isize - slot as isize - 1);
                } else {
                    limit -= ALIGN_BITS;
                    rc_direct!(rc, rc_in_ptr, distance, limit);
                    distance <<= ALIGN_BITS;
                    limit = ALIGN_BITS;
                    reversed = true;
                    probs = ::core::ptr::addr_of_mut!((*coder).pos_align) as *mut probability;
                }
                let log = undo.part(probs, limit as usize);
                let mut tree = 1;
                let mut low_bits = 0;
                for shift in 0..limit {
                    let index = if reversed {
                        low_bits + (1 << shift)
                    } else {
                        tree
                    };
                    let prob = probs.add(index as usize);
                    log.add(shift as usize).write([index as u16, *prob]);
                    rc_normalize!(rc, rc_in_ptr);
                    let bit = rc_bit(&mut rc, prob) as u32;
                    tree = (tree << 1) + bit;
                    low_bits += bit << shift;
                }
                distance = distance.wrapping_add(low_bits);
            }
            stop_if_too_long!();
            len = match_len;
            state = if state < LIT_STATES {
                STATE_LIT_MATCH
            } else {
                STATE_NONLIT_MATCH
            };
            (rep0, rep1, rep2, rep3) = (distance, rep0, rep1, rep2);
            if rep0 == UINT32_MAX {
                *rc_ref = rc;
                *rc_in_ptr_ref = rc_in_ptr;
                break FastLoopEnd::EndMarker;
            }
            if unlikely(!window.is_distance_valid(rep0)) {
                *rc_ref = rc;
                *rc_in_ptr_ref = rc_in_ptr;
                break FastLoopEnd::Corrupt;
            }
        } else {
            if unlikely(!window.is_distance_valid(0)) {
                stop_if_too_long!();
                *rc_ref = rc;
                *rc_in_ptr_ref = rc_in_ptr;
                break FastLoopEnd::Corrupt;
            }
            let mut reps = (rep0, rep1, rep2, rep3);
            if is_bit_0!(decoder_is_rep0_prob(coder, state)) {
                if is_bit_0!(decoder_is_rep0_long_row(coder, state).add(pos_state as usize)) {
                    stop_if_too_long!();
                    state = if state < LIT_STATES {
                        STATE_LIT_SHORTREP
                    } else {
                        STATE_NONLIT_REP
                    };
                    window.put(*window.at_distance(rep0));
                    continue;
                }
            } else if is_bit_0!(decoder_is_rep1_prob(coder, state)) {
                reps = (rep1, rep0, rep2, rep3);
            } else if is_bit_0!(decoder_is_rep2_prob(coder, state)) {
                reps = (rep2, rep0, rep1, rep3);
            } else {
                reps = (rep3, rep0, rep1, rep2);
            }
            let match_len = length!(::core::ptr::addr_of_mut!((*coder).rep_len_decoder));
            stop_if_too_long!();
            len = match_len;
            (rep0, rep1, rep2, rep3) = reps;
            state = state_after_long_rep(state) as u32;
        }
        if window.repeat(rep0, &mut len) {
            *rc_ref = rc;
            *rc_in_ptr_ref = rc_in_ptr;
            break FastLoopEnd::Copy;
        }
    };
    dictptr.pos = window.offset();
    (*coder).state = state as lzma_lzma_state;
    (*coder).rep0 = rep0;
    (*coder).rep1 = rep1;
    (*coder).rep2 = rep2;
    (*coder).rep3 = rep3;
    (*coder).len = len;
    end
}
/// Decode the last bytes of the input with `lzma_decode_careful`. `None` when all of the
/// input is used and the next symbol needs more.
#[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
#[inline(never)]
unsafe fn decode_tail(
    coder: &mut lzma_lzma1_decoder,
    dict: &mut lzma_dict,
    rc: &mut lzma_range_decoder,
    rc_in_ptr: &mut *const u8,
    rc_in_end: *const u8,
) -> Option<FastLoopEnd> {
    // From a copy, because there have to be bytes to read behind the end. Before this
    // input comes what an earlier call has left.
    let avail = rc_in_end.offset_from_unsigned(*rc_in_ptr);
    let before = coder.tail_len as usize;
    let used = avail.min(IN_REQUIRED);
    let mut bytes = [0u8; 3 * IN_REQUIRED + 4];
    let start = bytes.as_mut_ptr();
    copy_bytes(coder.tail.as_ptr(), start, before);
    copy_bytes(*rc_in_ptr, start.add(before), used);
    let end = start.add(before + used).cast_const();
    let enough = if used == avail {
        end.wrapping_add(1)
    } else {
        start.add(before).cast_const()
    };
    let dict_start = dict.pos;
    let mut ptr = start.cast_const();
    let result = lzma_decode_careful(coder, dict, rc, &mut ptr, end, enough);
    let left = end.offset_from_unsigned(ptr);
    coder.is_dense = dict.pos - dict_start > DENSE_OUTPUT * used as size_t;
    if used == avail && matches!(result, FastLoopEnd::Limit) && dict.pos != dict.limit {
        copy_bytes(ptr, coder.tail.as_mut_ptr(), left);
        coder.tail_len = left as u32;
        *rc_in_ptr = rc_in_end;
        return None;
    }
    coder.tail_len = 0;
    *rc_in_ptr = rc_in_ptr.add(used - left);
    Some(result)
}

/// Give `tail` to the resumable code. This is for a call without room in the output, where
/// C goes on with the bits of a symbol until it has to write.
#[cold]
#[inline(never)]
unsafe fn decode_tail_bit_by_bit(coder: &mut lzma_lzma1_decoder, dict: *mut lzma_dict) {
    let tail = coder.tail;
    let tail_len = coder.tail_len as size_t;
    let mut tail_pos = 0;
    coder.tail_len = 0;
    let ret = lzma_decode(
        coder,
        dict,
        tail.as_ptr(),
        &mut tail_pos,
        tail_len,
        tail_len,
    );
    debug_assert!(ret == LZMA_OK && tail_pos == tail_len);
}

#[inline(always)]
fn has_tail(coder: &lzma_lzma1_decoder) -> bool {
    coder.tail_len != 0
}

/// With less input than this, it is faster to decode bit by bit.
const CAREFUL_MIN: usize = 3;

/// Decode until the input, the output or the data ends.
///
/// `lzma_decode_fast` does nearly all of the work. The code here decodes what is
/// left: symbols near the end of the input, which may stop at any bit. Everything
/// that such a stop has to keep is in `coder` all the time.
///
/// The input for this decoder ends at `in_size`, but `input` has `in_readable` bytes.
/// `lzma_decode_fast` reads ahead of what it uses, and can go on until `in_size` when
/// there is enough behind it.
pub(crate) unsafe fn lzma_decode(
    coder: &mut lzma_lzma1_decoder,
    dictptr: *mut lzma_dict,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    in_readable: size_t,
) -> lzma_ret {
    if coder.sequence == SEQ_COPY {
        // A long match can fill the output of many calls. No input is needed then.
        let dict = &mut *dictptr;
        let room = dict.limit - dict.pos;
        if coder.len as size_t > room && coder.uncompressed_size > room as lzma_vli {
            dict_repeat(dict, coder.rep0, &mut coder.len);
            dict.full = dict_full(dict);
            if coder.uncompressed_size != LZMA_VLI_UNKNOWN {
                coder.uncompressed_size -= room as lzma_vli;
            }
            return LZMA_OK;
        }
    }
    if in_readable - *in_pos <= IN_REQUIRED as size_t
        && ((*dictptr).full < EARLY_OUTPUT || coder.is_dense)
        && !has_tail(coder)
    {
        return if coder.is_dense {
            decode_with_branches::<true>(coder, dictptr, input, in_pos, in_size)
        } else {
            decode_with_branches::<false>(coder, dictptr, input, in_pos, in_size)
        };
    }
    if in_readable - *in_pos < CAREFUL_MIN as size_t && !has_tail(coder) {
        return decode_short(coder, dictptr, input, in_pos, in_size, in_readable);
    }
    decode_long(coder, dictptr, input, in_pos, in_size, in_readable)
}

// These are functions of their own because in one function, they would have to share the
// registers.
#[inline(never)]
unsafe fn decode_long(
    coder: &mut lzma_lzma1_decoder,
    dictptr: *mut lzma_dict,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    in_readable: size_t,
) -> lzma_ret {
    decode_symbols::<true>(coder, dictptr, input, in_pos, in_size, in_readable)
}

#[inline(never)]
unsafe fn decode_short(
    coder: &mut lzma_lzma1_decoder,
    dictptr: *mut lzma_dict,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    in_readable: size_t,
) -> lzma_ret {
    decode_symbols::<false>(coder, dictptr, input, in_pos, in_size, in_readable)
}

/// What `lzma_decode` does. Without `LONG` there is so little input that neither
/// `lzma_decode_fast` nor `lzma_decode_careful` is of use.
#[inline(always)]
unsafe fn decode_symbols<const LONG: bool>(
    coder: &mut lzma_lzma1_decoder,
    dictptr: *mut lzma_dict,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
    in_readable: size_t,
) -> lzma_ret {
    if LONG && unlikely(has_tail(coder)) {
        if *in_pos == in_size {
            return LZMA_OK;
        }
        if (*dictptr).pos == (*dictptr).limit {
            decode_tail_bit_by_bit(coder, dictptr);
        }
    }
    #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
    let careful =
        LONG && (in_size - *in_pos >= CAREFUL_MIN as size_t || coder.is_dense || has_tail(coder));
    let init_ret: lzma_ret =
        rc_read_init(::core::ptr::addr_of_mut!(coder.rc), input, in_pos, in_size);
    if init_ret != LZMA_STREAM_END {
        return init_ret;
    }
    // C works on a copy. The caller has just written some of the fields one by one, and
    // vector loads for a copy would have to wait until that is in the cache.
    let dict: &mut lzma_dict = &mut *dictptr;
    let dict_limit: size_t = dict.limit;
    let dict_start: size_t = dict.pos;
    let mut rc: lzma_range_decoder = coder.rc;
    let mut rc_in_ptr: *const u8 = input.add(*in_pos);
    let rc_in_start = rc_in_ptr;
    let rc_in_end: *const u8 = input.add(in_size);
    // lzma_decode_fast reads and advances rc_in_ptr without ever comparing it against
    // rc_in_end, so the soundness of every unsafe read there rests on this reservation
    // alone. The bound is taken from the C source as-is and is not re-derived here.
    //
    // A symbol can begin right at `in_size`, as the range coder doesn't need a new
    // byte for every one of them. When a symbol turns out to end behind `in_size`,
    // it is taken back below.
    let rc_in_fast_end: *const u8 = if in_readable - *in_pos <= IN_REQUIRED as size_t {
        rc_in_ptr
    } else {
        input.add((in_readable - IN_REQUIRED as size_t).min(in_size + 1))
    };
    let mut might_finish_without_eopm: bool = false;
    if coder.uncompressed_size != LZMA_VLI_UNKNOWN
        && coder.uncompressed_size <= dict.limit.wrapping_sub(dict.pos) as lzma_vli
    {
        dict.limit = dict.pos.wrapping_add(coder.uncompressed_size as size_t);
        might_finish_without_eopm = true;
    }

    let mut sequence = coder.sequence;
    let mut ret: lzma_ret = 'decode: loop {
        // Stop here, to go on with the step $sequence in the next call.
        macro_rules! pause {
            ($sequence:expr) => {{
                coder.sequence = $sequence;
                break 'decode LZMA_OK;
            }};
        }
        // rc_normalize_safe in range_decoder.h.
        macro_rules! normalize {
            ($sequence:expr) => {
                if !rc_normalize_resumable(&mut rc, &mut rc_in_ptr, rc_in_end) {
                    pause!($sequence);
                }
            };
        }
        // rc_if_0_safe in range_decoder.h with the update of the probability.
        macro_rules! bit {
            ($prob:expr, $sequence:expr) => {{
                normalize!($sequence);
                rc_bit(&mut rc, $prob)
            }};
        }
        // rc_bit_safe in range_decoder.h, repeated until `symbol` is complete.
        macro_rules! bittree {
            ($limit:expr, $sequence:expr) => {
                let done = if LONG {
                    rc_bittree_resumable(coder, &mut rc, &mut rc_in_ptr, rc_in_end, $limit)
                } else {
                    rc_bittree_bits(coder, &mut rc, &mut rc_in_ptr, rc_in_end, $limit)
                };
                if !done {
                    pause!($sequence);
                }
            };
        }

        // What to do when `lzma_decode_fast` or `lzma_decode_careful` returned.
        macro_rules! fast_loop_end {
            ($end:expr) => {
                match $end {
                    FastLoopEnd::Limit => {}
                    FastLoopEnd::Copy => pause!(SEQ_COPY),
                    FastLoopEnd::EndMarker => {
                        if !coder.eopm_is_valid {
                            break LZMA_DATA_ERROR;
                        }
                        sequence = SEQ_EOPM;
                        continue;
                    }
                    FastLoopEnd::Corrupt => break LZMA_DATA_ERROR,
                }
            };
        }

        match sequence {
            SEQ_NORMALIZE | SEQ_IS_MATCH => {
                if LONG && rc_in_ptr < rc_in_fast_end && dict.pos != dict.limit && !has_tail(coder)
                {
                    let mut last_symbol_pos: size_t = 0;
                    let end = lzma_decode_fast(
                        coder,
                        dict,
                        &mut rc,
                        &mut rc_in_ptr,
                        rc_in_fast_end,
                        &mut last_symbol_pos,
                    );
                    if rc_in_ptr > rc_in_end {
                        // Only LZMA2 gets here, and only when the size of a chunk is
                        // wrong. It returns an error because all of `in_size` is used,
                        // so it is enough to restore what the caller can see.
                        dict.pos = last_symbol_pos;
                        rc_in_ptr = rc_in_end;
                        pause!(SEQ_IS_MATCH);
                    }
                    fast_loop_end!(end);
                }
                #[cfg(all(target_arch = "x86_64", target_pointer_width = "64"))]
                if LONG && careful && dict.pos != dict.limit {
                    match decode_tail(coder, dict, &mut rc, &mut rc_in_ptr, rc_in_end) {
                        None => pause!(SEQ_IS_MATCH),
                        Some(FastLoopEnd::Limit) if dict.pos != dict.limit => continue,
                        Some(end) => fast_loop_end!(end),
                    }
                }

                if might_finish_without_eopm && dict.pos == dict.limit {
                    normalize!(SEQ_NORMALIZE);
                    if rc.code == 0 {
                        break LZMA_STREAM_END;
                    }
                    if !coder.allow_eopm {
                        break LZMA_DATA_ERROR;
                    }
                    coder.eopm_is_valid = true;
                }

                let state = coder.state as u32;
                let pos_state = dict.pos & coder.pos_mask as size_t;
                if bit!(
                    decoder_is_match_row(coder, state).add(pos_state as usize),
                    SEQ_IS_MATCH
                ) {
                    sequence = SEQ_IS_REP;
                    continue;
                }

                let literal = ::core::ptr::addr_of_mut!(coder.literal) as *mut probability;
                let subcoder = ((dict.pos << 8).wrapping_add(dict_get0(dict) as size_t)
                    & coder.literal_mask as size_t)
                    << coder.literal_context_bits;
                set_probs(coder, literal.add((3 * subcoder) as usize));
                coder.symbol = 1;
                if state < LIT_STATES {
                    coder.state = if state <= STATE_SHORTREP_LIT_LIT {
                        STATE_LIT_LIT
                    } else {
                        state.wrapping_sub(3)
                    } as lzma_lzma_state;
                    sequence = SEQ_LITERAL;
                } else {
                    coder.state = if state <= STATE_LIT_SHORTREP {
                        state.wrapping_sub(3)
                    } else {
                        state.wrapping_sub(6)
                    } as lzma_lzma_state;
                    coder.len = (dict_get(dict, coder.rep0) as u32) << 1;
                    coder.offset = 0x100;
                    sequence = SEQ_LITERAL_MATCHED;
                }
            }
            SEQ_LITERAL => {
                bittree!(1 << 8, SEQ_LITERAL);
                sequence = SEQ_LITERAL_WRITE;
            }
            SEQ_LITERAL_MATCHED => {
                let done = if LONG {
                    rc_matched_literal_resumable(coder, &mut rc, &mut rc_in_ptr, rc_in_end)
                } else {
                    rc_matched_literal_bits(coder, &mut rc, &mut rc_in_ptr, rc_in_end)
                };
                if !done {
                    pause!(SEQ_LITERAL_MATCHED);
                }
                sequence = SEQ_LITERAL_WRITE;
            }
            SEQ_LITERAL_WRITE => {
                if dict_put_safe(dict, coder.symbol as u8) {
                    pause!(SEQ_LITERAL_WRITE);
                }
                sequence = SEQ_IS_MATCH;
            }

            SEQ_IS_REP => {
                let state = coder.state as u32;
                if bit!(decoder_is_rep_prob(coder, state), SEQ_IS_REP) {
                    if !dict_is_distance_valid(dict, 0) {
                        break LZMA_DATA_ERROR;
                    }
                    sequence = SEQ_IS_REP0;
                } else {
                    coder.state = if state < LIT_STATES {
                        STATE_LIT_MATCH
                    } else {
                        STATE_NONLIT_MATCH
                    } as lzma_lzma_state;
                    coder.rep3 = coder.rep2;
                    coder.rep2 = coder.rep1;
                    coder.rep1 = coder.rep0;
                    sequence = SEQ_MATCH_LEN_CHOICE;
                }
            }

            // The length of a match and the length of a repeated match are coded
            // in the same way.
            SEQ_MATCH_LEN_CHOICE
            | SEQ_REP_LEN_CHOICE
            | SEQ_MATCH_LEN_CHOICE2
            | SEQ_REP_LEN_CHOICE2 => {
                let is_match =
                    sequence == SEQ_MATCH_LEN_CHOICE || sequence == SEQ_MATCH_LEN_CHOICE2;
                let len_decoder: *mut lzma_length_decoder = if is_match {
                    ::core::ptr::addr_of_mut!(coder.match_len_decoder)
                } else {
                    ::core::ptr::addr_of_mut!(coder.rep_len_decoder)
                };
                let pos_state = dict.pos as u32 & coder.pos_mask;
                if sequence == SEQ_MATCH_LEN_CHOICE || sequence == SEQ_REP_LEN_CHOICE {
                    if bit!(::core::ptr::addr_of_mut!((*len_decoder).choice), sequence) {
                        sequence = if is_match {
                            SEQ_MATCH_LEN_CHOICE2
                        } else {
                            SEQ_REP_LEN_CHOICE2
                        };
                        continue;
                    }
                    set_probs(coder, length_low_row(len_decoder, pos_state));
                    coder.limit = LEN_LOW_SYMBOLS;
                    coder.len = MATCH_LEN_MIN;
                } else if bit!(::core::ptr::addr_of_mut!((*len_decoder).choice2), sequence) {
                    set_probs(coder, length_high_probs(len_decoder));
                    coder.limit = LEN_HIGH_SYMBOLS;
                    coder.len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS + LEN_MID_SYMBOLS;
                } else {
                    set_probs(coder, length_mid_row(len_decoder, pos_state));
                    coder.limit = LEN_MID_SYMBOLS;
                    coder.len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS;
                }
                coder.symbol = 1;
                sequence = if is_match {
                    SEQ_MATCH_LEN_BITTREE
                } else {
                    SEQ_REP_LEN_BITTREE
                };
            }
            SEQ_REP_LEN_BITTREE => {
                bittree!(coder.limit, SEQ_REP_LEN_BITTREE);
                coder.len = coder
                    .len
                    .wrapping_add(coder.symbol.wrapping_sub(coder.limit));
                sequence = SEQ_COPY;
            }
            SEQ_MATCH_LEN_BITTREE => {
                bittree!(coder.limit, SEQ_MATCH_LEN_BITTREE);
                coder.len = coder
                    .len
                    .wrapping_add(coder.symbol.wrapping_sub(coder.limit));
                let dist_state = if coder.len < DIST_STATES + MATCH_LEN_MIN {
                    coder.len.wrapping_sub(MATCH_LEN_MIN)
                } else {
                    DIST_STATES - 1
                };
                let dist_slot = decoder_dist_slot_row(coder, dist_state);
                set_probs(coder, dist_slot);
                coder.symbol = 1;
                sequence = SEQ_DIST_SLOT;
            }

            SEQ_DIST_SLOT => {
                bittree!(DIST_SLOTS, SEQ_DIST_SLOT);
                let slot = coder.symbol.wrapping_sub(DIST_SLOTS);
                if slot < DIST_MODEL_START {
                    coder.rep0 = slot;
                    if !dict_is_distance_valid(dict, coder.rep0 as size_t) {
                        break LZMA_DATA_ERROR;
                    }
                    sequence = SEQ_COPY;
                    continue;
                }
                coder.limit = (slot >> 1).wrapping_sub(1);
                coder.rep0 = (2u32).wrapping_add(slot & 1);
                if slot < DIST_MODEL_END {
                    coder.rep0 <<= coder.limit;
                    let pos_special =
                        ::core::ptr::addr_of_mut!(coder.pos_special) as *mut probability;
                    set_probs(
                        coder,
                        pos_special.offset(coder.rep0 as isize - slot as isize - 1),
                    );
                    coder.symbol = 1;
                    coder.offset = 0;
                    sequence = SEQ_DIST_MODEL;
                } else {
                    coder.limit = coder.limit.wrapping_sub(ALIGN_BITS);
                    sequence = SEQ_DIRECT;
                }
            }
            SEQ_DIST_MODEL => {
                loop {
                    let prob = get_probs(coder).add(coder.symbol as usize);
                    let bit = bit!(prob, SEQ_DIST_MODEL) as u32;
                    coder.symbol = (coder.symbol << 1).wrapping_add(bit);
                    coder.rep0 = coder.rep0.wrapping_add(bit << coder.offset);
                    coder.offset += 1;
                    if coder.offset >= coder.limit {
                        break;
                    }
                }
                if !dict_is_distance_valid(dict, coder.rep0 as size_t) {
                    break LZMA_DATA_ERROR;
                }
                sequence = SEQ_COPY;
            }
            SEQ_DIRECT => {
                loop {
                    normalize!(SEQ_DIRECT);
                    // rc_direct in range_decoder.h.
                    rc.range >>= 1;
                    rc.code = rc.code.wrapping_sub(rc.range);
                    let bound = 0u32.wrapping_sub(rc.code >> 31);
                    rc.code = rc.code.wrapping_add(rc.range & bound);
                    coder.rep0 = (coder.rep0 << 1).wrapping_add(bound.wrapping_add(1));
                    coder.limit -= 1;
                    if coder.limit == 0 {
                        break;
                    }
                }
                coder.rep0 <<= ALIGN_BITS;
                coder.symbol = 0;
                coder.offset = 1;
                sequence = SEQ_ALIGN;
            }
            SEQ_ALIGN => {
                loop {
                    let index = coder.offset.wrapping_add(coder.symbol);
                    if bit!(decoder_pos_align_prob(coder, index), SEQ_ALIGN) {
                        coder.symbol = coder.symbol.wrapping_add(coder.offset);
                    }
                    coder.offset <<= 1;
                    if coder.offset >= ALIGN_SIZE {
                        break;
                    }
                }
                coder.rep0 = coder.rep0.wrapping_add(coder.symbol);
                if coder.rep0 == UINT32_MAX {
                    // The end marker.
                    if !coder.eopm_is_valid {
                        break LZMA_DATA_ERROR;
                    }
                    sequence = SEQ_EOPM;
                    continue;
                }
                if !dict_is_distance_valid(dict, coder.rep0 as size_t) {
                    break LZMA_DATA_ERROR;
                }
                sequence = SEQ_COPY;
            }
            SEQ_EOPM => {
                normalize!(SEQ_EOPM);
                break if rc.code == 0 {
                    LZMA_STREAM_END
                } else {
                    LZMA_DATA_ERROR
                };
            }

            SEQ_IS_REP0 => {
                let state = coder.state as u32;
                sequence = if bit!(decoder_is_rep0_prob(coder, state), SEQ_IS_REP0) {
                    SEQ_IS_REP1
                } else {
                    SEQ_IS_REP0_LONG
                };
            }
            SEQ_IS_REP0_LONG => {
                let state = coder.state as u32;
                let pos_state = dict.pos & coder.pos_mask as size_t;
                if bit!(
                    decoder_is_rep0_long_row(coder, state).add(pos_state as usize),
                    SEQ_IS_REP0_LONG
                ) {
                    coder.state = state_after_long_rep(state);
                    sequence = SEQ_REP_LEN_CHOICE;
                } else {
                    coder.state = if state < LIT_STATES {
                        STATE_LIT_SHORTREP
                    } else {
                        STATE_NONLIT_REP
                    } as lzma_lzma_state;
                    sequence = SEQ_SHORTREP;
                }
            }
            SEQ_SHORTREP => {
                let byte = dict_get(dict, coder.rep0);
                if dict_put_safe(dict, byte) {
                    pause!(SEQ_SHORTREP);
                }
                sequence = SEQ_IS_MATCH;
            }
            SEQ_IS_REP1 => {
                let state = coder.state as u32;
                if bit!(decoder_is_rep1_prob(coder, state), SEQ_IS_REP1) {
                    sequence = SEQ_IS_REP2;
                    continue;
                }
                (coder.rep0, coder.rep1) = (coder.rep1, coder.rep0);
                coder.state = state_after_long_rep(state);
                sequence = SEQ_REP_LEN_CHOICE;
            }
            SEQ_IS_REP2 => {
                let state = coder.state as u32;
                let distance = if bit!(decoder_is_rep2_prob(coder, state), SEQ_IS_REP2) {
                    let rep3 = coder.rep3;
                    coder.rep3 = coder.rep2;
                    rep3
                } else {
                    coder.rep2
                };
                coder.rep2 = coder.rep1;
                coder.rep1 = coder.rep0;
                coder.rep0 = distance;
                coder.state = state_after_long_rep(state);
                sequence = SEQ_REP_LEN_CHOICE;
            }

            SEQ_COPY => {
                if dict_repeat(dict, coder.rep0, ::core::ptr::addr_of_mut!(coder.len)) {
                    pause!(SEQ_COPY);
                }
                sequence = SEQ_IS_MATCH;
            }
            _ => break LZMA_PROG_ERROR,
        }
    };

    if unlikely(dict.pos - dict_start > DENSE_OUTPUT) && !(LONG && has_tail(coder)) {
        let used = rc_in_ptr.offset_from_unsigned(rc_in_start) as size_t;
        coder.is_dense = dict.pos - dict_start > DENSE_OUTPUT * used;
    }
    dict.limit = dict_limit;
    dict.full = dict_full(dict);
    coder.rc = rc;
    *in_pos = rc_in_ptr.offset_from_unsigned(input);
    if coder.uncompressed_size != LZMA_VLI_UNKNOWN {
        coder.uncompressed_size = (*coder)
            .uncompressed_size
            .wrapping_sub(dict.pos.wrapping_sub(dict_start) as lzma_vli);
        if coder.uncompressed_size == 0
            && ret == LZMA_OK
            && (coder.sequence == SEQ_LITERAL_WRITE
                || coder.sequence == SEQ_SHORTREP
                || coder.sequence == SEQ_COPY)
        {
            ret = LZMA_DATA_ERROR;
        }
    }
    if ret == LZMA_STREAM_END {
        coder.rc.range = UINT32_MAX;
        coder.rc.code = 0;
        coder.rc.init_bytes_left = 5;
        coder.sequence = SEQ_IS_MATCH;
    }
    ret
}
pub(crate) unsafe fn lzma_decoder_uncompressed(
    coder: &mut lzma_lzma1_decoder,
    uncompressed_size: lzma_vli,
    allow_eopm: bool,
) {
    coder.uncompressed_size = uncompressed_size;
    coder.allow_eopm = allow_eopm;
    coder.eopm_is_valid = uncompressed_size == LZMA_VLI_UNKNOWN;
}
pub(crate) unsafe fn lzma_decoder_reset(coder: &mut lzma_lzma1_decoder, opt: *const c_void) {
    let options: *const lzma_options_lzma = opt as *const lzma_options_lzma;
    coder.pos_mask = (1u32 << (*options).pb).wrapping_sub(1) as u32;
    literal_init(
        ::core::ptr::addr_of_mut!(coder.literal) as *mut probability,
        (*options).lc,
        (*options).lp,
    );
    coder.literal_context_bits = (*options).lc;
    coder.literal_mask = (0x100u32 << (*options).lp).wrapping_sub(0x100 >> (*options).lc);
    coder.state = STATE_LIT_LIT;
    coder.rep0 = 0;
    coder.rep1 = 0;
    coder.rep2 = 0;
    coder.rep3 = 0;
    coder.rc.range = UINT32_MAX;
    coder.rc.code = 0;
    coder.rc.init_bytes_left = 5;
    // The other probabilities are between `literal` and `rc`. C sets the ones that are
    // in use with these options. They all take less time together.
    const START: usize = core::mem::offset_of!(lzma_lzma1_decoder, is_match);
    const END: usize = core::mem::offset_of!(lzma_lzma1_decoder, rep_len_decoder)
        + core::mem::size_of::<lzma_length_decoder>();
    probs_init(
        (coder as *mut lzma_lzma1_decoder)
            .cast::<u8>()
            .add(START)
            .cast::<probability>(),
        (END - START) / core::mem::size_of::<probability>(),
    );
    coder.sequence = SEQ_IS_MATCH;
    coder.probs_offset = 0;
    coder.symbol = 0;
    coder.limit = 0;
    coder.offset = 0;
    coder.len = 0;
    coder.tail_len = 0;
    coder.is_dense = false;
}
pub unsafe fn lzma_lzma_decoder_create(
    lz: *mut lzma_lz_decoder,
    allocator: Allocator<'_>,
    options: *const lzma_options_lzma,
    lz_options: *mut lzma_lz_options,
) -> lzma_ret {
    if !matches!(*lz, lzma_lz_decoder::Lzma1(_)) {
        let coder = crate::alloc::internal_alloc_object::<lzma_lzma1_decoder>(allocator);
        if coder.is_null() {
            return LZMA_MEM_ERROR;
        }
        *lz = lzma_lz_decoder::Lzma1(coder);
    }
    (*lz_options).dict_size = (*options).dict_size as size_t;
    (*lz_options).preset_dict = (*options).preset_dict;
    (*lz_options).preset_dict_size = (*options).preset_dict_size as size_t;
    LZMA_OK
}
unsafe fn lzma_decoder_init(
    lz: *mut lzma_lz_decoder,
    allocator: Allocator<'_>,
    id: lzma_vli,
    options: *const c_void,
    lz_options: *mut lzma_lz_options,
) -> lzma_ret {
    if !is_lclppb_valid(options as *const lzma_options_lzma) {
        return LZMA_PROG_ERROR;
    }
    let mut uncomp_size: lzma_vli = LZMA_VLI_UNKNOWN;
    let mut allow_eopm: bool = true;
    if id == LZMA_FILTER_LZMA1EXT {
        let opt: *const lzma_options_lzma = options as *const lzma_options_lzma;
        if (*opt).ext_flags & !(LZMA_LZMA1EXT_ALLOW_EOPM as u32) != 0 {
            return LZMA_OPTIONS_ERROR;
        }
        uncomp_size = ((*opt).ext_size_low as u64).wrapping_add(((*opt).ext_size_high as u64) << 32)
            as lzma_vli;
        allow_eopm = (*opt).ext_flags & LZMA_LZMA1EXT_ALLOW_EOPM as u32 != 0
            || uncomp_size == LZMA_VLI_UNKNOWN;
    }
    let ret: lzma_ret = lzma_lzma_decoder_create(
        lz,
        allocator,
        options as *const lzma_options_lzma,
        lz_options,
    );
    if ret != LZMA_OK {
        return ret;
    }
    (*lz).reset(options);
    (*lz).set_uncompressed(uncomp_size, allow_eopm);
    LZMA_OK
}
/// `lzma_lzma_decoder_init` for `lzma_filter_info`. `lzma_next_filter_init` compares it, and
/// only a copy of the same value is sure to be equal: see `lzma_next_coder_init`.
pub(crate) static LZMA1_DECODER_INIT: lzma_init_function = Some(lzma_lzma_decoder_init);
unsafe fn lzma_lzma_decoder_init(
    next: *mut lzma_next_coder,
    allocator: Allocator<'_>,
    filters: CoderChain<'_>,
) -> lzma_ret {
    lzma_lz_decoder_init(
        next,
        allocator,
        filters,
        lzma_decoder_init
            as unsafe fn(
                *mut lzma_lz_decoder,
                Allocator<'_>,
                lzma_vli,
                *const c_void,
                *mut lzma_lz_options,
            ) -> lzma_ret,
    )
}
pub unsafe fn lzma_lzma_lclppb_decode(options: *mut lzma_options_lzma, mut byte: u8) -> bool {
    if byte > (4 * 5 + 4) * 9 + 8 {
        return true;
    }
    (*options).pb = (byte / (9 * 5)) as u32;
    byte = (byte as u32).wrapping_sub((*options).pb.wrapping_mul(9u32).wrapping_mul(5)) as u8;
    (*options).lp = (byte / 9) as u32;
    (*options).lc = (byte as u32).wrapping_sub((*options).lp.wrapping_mul(9));
    (*options).lc.wrapping_add((*options).lp) > LZMA_LCLP_MAX
}
pub(crate) unsafe fn lzma_lzma_decoder_memusage_nocheck(options: *const c_void) -> u64 {
    let opt: *const lzma_options_lzma = options as *const lzma_options_lzma;
    (core::mem::size_of::<lzma_lzma1_decoder>() as u64)
        .wrapping_add(lzma_lz_decoder_memusage((*opt).dict_size as size_t))
}
pub(crate) unsafe fn lzma_lzma_decoder_memusage(options: *const c_void) -> u64 {
    if !is_lclppb_valid(options as *const lzma_options_lzma) {
        return UINT64_MAX;
    }
    lzma_lzma_decoder_memusage_nocheck(options)
}
pub(crate) unsafe fn lzma_lzma_props_decode(
    options: *mut *mut c_void,
    allocator: Allocator<'_>,
    props: *const u8,
    props_size: size_t,
) -> lzma_ret {
    if props_size != 5 {
        return LZMA_OPTIONS_ERROR;
    }
    let opt: *mut lzma_options_lzma =
        crate::alloc::internal_alloc_object::<lzma_options_lzma>(allocator);
    if opt.is_null() {
        return LZMA_MEM_ERROR;
    }
    if lzma_lzma_lclppb_decode(opt, *props) {
        crate::alloc::internal_free(opt, allocator);
        return LZMA_OPTIONS_ERROR;
    } else {
        (*opt).dict_size = read32le(&*props.add(1).cast::<[u8; 4]>());
        (*opt).preset_dict = core::ptr::null();
        (*opt).preset_dict_size = 0;
        *options = opt as *mut c_void;
        return LZMA_OK;
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dict_put_writes_at_pos_via_add() {
        let mut storage = [0u8; 8];
        let mut dict = lzma_dict {
            buf: storage.as_mut_ptr(),
            pos: 3,
            full: 3,
            limit: 8,
            size: 8,
            has_wrapped: true,
            need_reset: false,
        };

        unsafe { dict_put(core::ptr::addr_of_mut!(dict), 0x5A) };
        assert_eq!(storage[3], 0x5A);
        assert_eq!(dict.pos, 4);
    }
}

/// `lzma_decode` in the way of the resumable mode of C: there is a branch on each bit, and the
/// state is in local variables until the input or the output ends. Then all of it is saved, so
/// that the next call goes on with the very same bit.
///
/// A processor that has learned the branches doesn't have to wait for the range decoder. This
/// is so for a small file that is decoded again and again, and for very repetitive data.
///
/// With `DENSE`, repeated matches are decoded without a jump to the next step. They are nearly
/// all that such data has. For other data, this is slower.
#[inline(never)]
unsafe fn decode_with_branches<const DENSE: bool>(
    coder: &mut lzma_lzma1_decoder,
    dictptr: *mut lzma_dict,
    input: *const u8,
    in_pos: *mut size_t,
    in_size: size_t,
) -> lzma_ret {
    let init_ret: lzma_ret =
        rc_read_init(::core::ptr::addr_of_mut!(coder.rc), input, in_pos, in_size);
    if init_ret != LZMA_STREAM_END {
        return init_ret;
    }
    let coder: *mut lzma_lzma1_decoder = coder;
    let buf: *mut u8 = (*dictptr).buf;
    let dict_size: size_t = (*dictptr).size;
    let dict_start: size_t = (*dictptr).pos;
    let mut dict_pos: size_t = dict_start;
    let mut dict_limit: size_t = (*dictptr).limit;
    let full_limit = (*dictptr).limit;
    let has_wrapped = (*dictptr).has_wrapped;
    let full = (*dictptr).full;
    let mut range: u32 = (*coder).rc.range;
    let mut code: u32 = (*coder).rc.code;
    let mut ptr: *const u8 = input.add(*in_pos);
    let end: *const u8 = input.add(in_size);
    let mut state: u32 = (*coder).state as u32;
    let mut rep0: u32 = (*coder).rep0;
    let mut rep1: u32 = (*coder).rep1;
    let mut rep2: u32 = (*coder).rep2;
    let mut rep3: u32 = (*coder).rep3;
    let mut symbol: u32 = (*coder).symbol;
    let mut limit: u32 = (*coder).limit;
    let mut offset: u32 = (*coder).offset;
    let mut len: u32 = (*coder).len;
    let mut probs: *mut probability = get_probs(&mut *coder);
    let pos_mask: u32 = (*coder).pos_mask;
    let mut pos_state: u32 = dict_pos as u32 & pos_mask;
    let mut might_finish_without_eopm = false;
    if (*coder).uncompressed_size != LZMA_VLI_UNKNOWN
        && (*coder).uncompressed_size <= dict_limit.wrapping_sub(dict_pos) as lzma_vli
    {
        dict_limit = dict_pos.wrapping_add((*coder).uncompressed_size as size_t);
        might_finish_without_eopm = true;
    }
    let mut sequence = (*coder).sequence;
    let out_sequence;
    let mut ret: lzma_ret = 'decode: loop {
        // Stop here, to go on with the step $sequence in the next call.
        macro_rules! pause {
            ($sequence:expr) => {{
                out_sequence = $sequence;
                break 'decode LZMA_OK;
            }};
        }
        // The end of the data, or an error.
        macro_rules! finish {
            ($ret:expr) => {{
                out_sequence = sequence;
                break 'decode $ret;
            }};
        }
        macro_rules! normalize {
            ($sequence:expr) => {
                if range < RC_TOP_VALUE as u32 {
                    if unlikely(ptr == end) {
                        pause!($sequence);
                    }
                    range <<= RC_SHIFT_BITS;
                    code = code << RC_SHIFT_BITS | *ptr as u32;
                    ptr = ptr.add(1);
                }
            };
        }
        // The empty `asm!` keeps LLVM from replacing the branch with conditional moves.
        macro_rules! bit {
            ($prob:expr, $sequence:expr, $if_0:block, $if_1:block) => {{
                normalize!($sequence);
                let prob: *mut probability = $prob;
                let value = *prob as u32;
                let bound = (range >> RC_BIT_MODEL_TOTAL_BITS).wrapping_mul(value);
                if code < bound {
                    range = bound;
                    *prob = (value + ((RC_BIT_MODEL_TOTAL - value) >> RC_MOVE_BITS)) as probability;
                    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                    core::arch::asm!("", options(nomem, nostack, preserves_flags));
                    $if_0
                } else {
                    range = range.wrapping_sub(bound);
                    code = code.wrapping_sub(bound);
                    *prob = (value - (value >> RC_MOVE_BITS)) as probability;
                    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
                    core::arch::asm!("", options(nomem, nostack, preserves_flags));
                    $if_1
                }
            }};
        }
        // One bit of a bit tree.
        macro_rules! tree_step {
            ($sequence:expr) => {
                bit!(probs.add(symbol as usize), $sequence, { symbol <<= 1 }, {
                    symbol = (symbol << 1) + 1
                })
            };
        }
        // The rest of a bit tree, whichever bit is next.
        macro_rules! bittree {
            ($limit:expr, $sequence:expr) => {
                loop {
                    tree_step!($sequence);
                    if symbol >= $limit {
                        break;
                    }
                }
            };
        }
        // All of a bit tree. Each bit has a branch of its own, which is easier to predict.
        macro_rules! whole_bittree {
            ($sequence:expr, [$($bit:tt)*]) => {
                $(
                    let _ = $bit;
                    tree_step!($sequence);
                )*
            };
        }
        macro_rules! byte_at {
            ($distance:expr) => {{
                let distance = $distance as size_t;
                *buf.add(
                    dict_pos
                        .wrapping_sub(distance)
                        .wrapping_sub(1)
                        .wrapping_add(if distance < dict_pos {
                            0
                        } else {
                            dict_size.wrapping_sub(LZ_DICT_REPEAT_MAX as size_t)
                        }),
                )
            }};
        }
        macro_rules! is_distance_valid {
            ($distance:expr) => {{
                let full = if has_wrapped {
                    full
                } else {
                    dict_pos.wrapping_sub(LZ_DICT_INIT_POS as size_t)
                };
                full > $distance as size_t
            }};
        }
        macro_rules! put {
            ($byte:expr, $sequence:expr) => {{
                if unlikely(dict_pos == dict_limit) {
                    pause!($sequence);
                }
                *buf.add(dict_pos) = $byte;
                dict_pos += 1;
            }};
        }
        macro_rules! copy {
            () => {{
                (*dictptr).pos = dict_pos;
                (*dictptr).limit = dict_limit;
                let mut left = len;
                let is_full = dict_repeat(dictptr, rep0, &mut left);
                len = left;
                (*dictptr).limit = full_limit;
                dict_pos = (*dictptr).pos;
                if is_full {
                    pause!(SEQ_COPY);
                }
            }};
        }
        macro_rules! length {
            ($decoder:expr, $choice:expr, $choice2:expr, $tree:expr) => {{
                let d: *mut lzma_length_decoder = $decoder;
                symbol = 1;
                bit!(
                    ::core::ptr::addr_of_mut!((*d).choice),
                    $choice,
                    {
                        probs = length_low_row(d, pos_state);
                        limit = LEN_LOW_SYMBOLS;
                        len = MATCH_LEN_MIN;
                        whole_bittree!($tree, [0 1 2]);
                    },
                    {
                        bit!(
                            ::core::ptr::addr_of_mut!((*d).choice2),
                            $choice2,
                            {
                                probs = length_mid_row(d, pos_state);
                                limit = LEN_MID_SYMBOLS;
                                len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS;
                                whole_bittree!($tree, [0 1 2]);
                            },
                            {
                                probs = length_high_probs(d);
                                limit = LEN_HIGH_SYMBOLS;
                                len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS + LEN_MID_SYMBOLS;
                                bittree!(LEN_HIGH_SYMBOLS, $tree);
                            }
                        );
                    }
                );
                len = len.wrapping_add(symbol.wrapping_sub(limit));
            }};
        }
        match sequence {
            SEQ_NORMALIZE | SEQ_IS_MATCH => loop {
                if unlikely(might_finish_without_eopm && dict_pos == dict_limit) {
                    normalize!(SEQ_NORMALIZE);
                    if code == 0 {
                        finish!(LZMA_STREAM_END);
                    }
                    if !(*coder).allow_eopm {
                        finish!(LZMA_DATA_ERROR);
                    }
                    (*coder).eopm_is_valid = true;
                }
                pos_state = dict_pos as u32 & pos_mask;
                bit!(
                    decoder_is_match_row(coder, state).add(pos_state as usize),
                    SEQ_IS_MATCH,
                    {
                        let literal =
                            ::core::ptr::addr_of_mut!((*coder).literal) as *mut probability;
                        let subcoder = ((dict_pos << 8)
                            .wrapping_add(*buf.add(dict_pos - 1) as size_t)
                            & (*coder).literal_mask as size_t)
                            << (*coder).literal_context_bits;
                        probs = literal.add((3 * subcoder) as usize);
                        symbol = 1;
                        if state < LIT_STATES {
                            state = if state <= STATE_SHORTREP_LIT_LIT {
                                STATE_LIT_LIT
                            } else {
                                state.wrapping_sub(3)
                            };
                            whole_bittree!(SEQ_LITERAL, [0 1 2 3 4 5 6 7]);
                            if !DENSE {
                                sequence = SEQ_LITERAL_WRITE;
                                break;
                            }
                            put!(symbol as u8, SEQ_LITERAL_WRITE);
                            continue;
                        } else {
                            state = if state <= STATE_LIT_SHORTREP {
                                state.wrapping_sub(3)
                            } else {
                                state.wrapping_sub(6)
                            };
                            len = (byte_at!(rep0) as u32) << 1;
                            offset = 0x100;
                            sequence = SEQ_LITERAL_MATCHED;
                            break;
                        }
                    },
                    {}
                );
                if !DENSE {
                    sequence = SEQ_IS_REP;
                    break;
                }
                bit!(
                    decoder_is_rep_prob(coder, state),
                    SEQ_IS_REP,
                    {
                        state = if state < LIT_STATES {
                            STATE_LIT_MATCH
                        } else {
                            STATE_NONLIT_MATCH
                        };
                        rep3 = rep2;
                        rep2 = rep1;
                        rep1 = rep0;
                        sequence = SEQ_MATCH_LEN_CHOICE;
                        break;
                    },
                    {
                        if !is_distance_valid!(0) {
                            finish!(LZMA_DATA_ERROR);
                        }
                        bit!(
                            decoder_is_rep0_prob(coder, state),
                            SEQ_IS_REP0,
                            {
                                bit!(
                                    decoder_is_rep0_long_row(coder, state).add(pos_state as usize),
                                    SEQ_IS_REP0_LONG,
                                    {
                                        state = if state < LIT_STATES {
                                            STATE_LIT_SHORTREP
                                        } else {
                                            STATE_NONLIT_REP
                                        };
                                        put!(byte_at!(rep0), SEQ_SHORTREP);
                                        continue;
                                    },
                                    {}
                                )
                            },
                            {
                                bit!(
                                    decoder_is_rep1_prob(coder, state),
                                    SEQ_IS_REP1,
                                    { (rep0, rep1) = (rep1, rep0) },
                                    {
                                        bit!(
                                            decoder_is_rep2_prob(coder, state),
                                            SEQ_IS_REP2,
                                            { (rep0, rep1, rep2) = (rep2, rep0, rep1) },
                                            { (rep0, rep1, rep2, rep3) = (rep3, rep0, rep1, rep2) }
                                        )
                                    }
                                )
                            }
                        );
                        state = state_after_long_rep(state) as u32;
                        length!(
                            ::core::ptr::addr_of_mut!((*coder).rep_len_decoder),
                            SEQ_REP_LEN_CHOICE,
                            SEQ_REP_LEN_CHOICE2,
                            SEQ_REP_LEN_BITTREE
                        );
                        copy!();
                    }
                );
            },
            SEQ_LITERAL => {
                bittree!(1 << 8, SEQ_LITERAL);
                sequence = SEQ_LITERAL_WRITE;
            }
            SEQ_LITERAL_MATCHED => {
                loop {
                    let match_bit = len & offset;
                    bit!(
                        probs.add((offset + match_bit + symbol) as usize),
                        SEQ_LITERAL_MATCHED,
                        {
                            symbol <<= 1;
                            offset &= !match_bit;
                        },
                        {
                            symbol = (symbol << 1) + 1;
                            offset &= match_bit;
                        }
                    );
                    len <<= 1;
                    if symbol >= 1 << 8 {
                        break;
                    }
                }
                sequence = SEQ_LITERAL_WRITE;
            }
            SEQ_LITERAL_WRITE => {
                put!(symbol as u8, SEQ_LITERAL_WRITE);
                sequence = SEQ_IS_MATCH;
            }
            SEQ_IS_REP => {
                bit!(
                    decoder_is_rep_prob(coder, state),
                    SEQ_IS_REP,
                    {
                        state = if state < LIT_STATES {
                            STATE_LIT_MATCH
                        } else {
                            STATE_NONLIT_MATCH
                        };
                        rep3 = rep2;
                        rep2 = rep1;
                        rep1 = rep0;
                        sequence = SEQ_MATCH_LEN_CHOICE;
                    },
                    {
                        if !is_distance_valid!(0) {
                            finish!(LZMA_DATA_ERROR);
                        }
                        sequence = SEQ_IS_REP0;
                    }
                );
            }
            SEQ_MATCH_LEN_CHOICE => {
                let d = ::core::ptr::addr_of_mut!((*coder).match_len_decoder);
                bit!(
                    ::core::ptr::addr_of_mut!((*d).choice),
                    SEQ_MATCH_LEN_CHOICE,
                    {
                        probs = length_low_row(d, pos_state);
                        limit = LEN_LOW_SYMBOLS;
                        len = MATCH_LEN_MIN;
                        symbol = 1;
                        sequence = SEQ_MATCH_LEN_BITTREE;
                    },
                    { sequence = SEQ_MATCH_LEN_CHOICE2 }
                );
            }
            SEQ_MATCH_LEN_CHOICE2 => {
                let d = ::core::ptr::addr_of_mut!((*coder).match_len_decoder);
                bit!(
                    ::core::ptr::addr_of_mut!((*d).choice2),
                    SEQ_MATCH_LEN_CHOICE2,
                    {
                        probs = length_mid_row(d, pos_state);
                        limit = LEN_MID_SYMBOLS;
                        len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS;
                    },
                    {
                        probs = length_high_probs(d);
                        limit = LEN_HIGH_SYMBOLS;
                        len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS + LEN_MID_SYMBOLS;
                    }
                );
                symbol = 1;
                sequence = SEQ_MATCH_LEN_BITTREE;
            }
            SEQ_REP_LEN_CHOICE => {
                let d = ::core::ptr::addr_of_mut!((*coder).rep_len_decoder);
                bit!(
                    ::core::ptr::addr_of_mut!((*d).choice),
                    SEQ_REP_LEN_CHOICE,
                    {
                        probs = length_low_row(d, pos_state);
                        limit = LEN_LOW_SYMBOLS;
                        len = MATCH_LEN_MIN;
                        symbol = 1;
                        sequence = SEQ_REP_LEN_BITTREE;
                    },
                    { sequence = SEQ_REP_LEN_CHOICE2 }
                );
            }
            SEQ_REP_LEN_CHOICE2 => {
                let d = ::core::ptr::addr_of_mut!((*coder).rep_len_decoder);
                bit!(
                    ::core::ptr::addr_of_mut!((*d).choice2),
                    SEQ_REP_LEN_CHOICE2,
                    {
                        probs = length_mid_row(d, pos_state);
                        limit = LEN_MID_SYMBOLS;
                        len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS;
                    },
                    {
                        probs = length_high_probs(d);
                        limit = LEN_HIGH_SYMBOLS;
                        len = MATCH_LEN_MIN + LEN_LOW_SYMBOLS + LEN_MID_SYMBOLS;
                    }
                );
                symbol = 1;
                sequence = SEQ_REP_LEN_BITTREE;
            }
            SEQ_REP_LEN_BITTREE => {
                bittree!(limit, SEQ_REP_LEN_BITTREE);
                len = len.wrapping_add(symbol.wrapping_sub(limit));
                sequence = SEQ_COPY;
            }
            SEQ_MATCH_LEN_BITTREE => {
                bittree!(limit, SEQ_MATCH_LEN_BITTREE);
                len = len.wrapping_add(symbol.wrapping_sub(limit));
                let dist_state = (len - MATCH_LEN_MIN).min(DIST_STATES - 1);
                probs = decoder_dist_slot_row(coder, dist_state);
                symbol = 1;
                sequence = SEQ_DIST_SLOT;
            }
            SEQ_DIST_SLOT => {
                while symbol < DIST_SLOTS {
                    tree_step!(SEQ_DIST_SLOT);
                }
                let slot = symbol - DIST_SLOTS;
                if slot < DIST_MODEL_START {
                    rep0 = slot;
                    if !is_distance_valid!(rep0) {
                        finish!(LZMA_DATA_ERROR);
                    }
                    sequence = SEQ_COPY;
                    continue;
                }
                limit = (slot >> 1) - 1;
                rep0 = 2 + (slot & 1);
                if slot < DIST_MODEL_END {
                    rep0 <<= limit;
                    probs = (::core::ptr::addr_of_mut!((*coder).pos_special) as *mut probability)
                        .offset(rep0 as isize - slot as isize - 1);
                    symbol = 1;
                    offset = 0;
                    sequence = SEQ_DIST_MODEL;
                } else {
                    limit -= ALIGN_BITS;
                    sequence = SEQ_DIRECT;
                }
            }
            SEQ_DIST_MODEL => {
                loop {
                    bit!(
                        probs.add(symbol as usize),
                        SEQ_DIST_MODEL,
                        { symbol <<= 1 },
                        {
                            symbol = (symbol << 1) + 1;
                            rep0 = rep0.wrapping_add(1 << offset);
                        }
                    );
                    offset += 1;
                    if offset >= limit {
                        break;
                    }
                }
                if !is_distance_valid!(rep0) {
                    finish!(LZMA_DATA_ERROR);
                }
                sequence = SEQ_COPY;
            }
            SEQ_DIRECT => {
                loop {
                    normalize!(SEQ_DIRECT);
                    range >>= 1;
                    code = code.wrapping_sub(range);
                    let bound = 0u32.wrapping_sub(code >> 31);
                    code = code.wrapping_add(range & bound);
                    rep0 = (rep0 << 1).wrapping_add(bound.wrapping_add(1));
                    limit -= 1;
                    if limit == 0 {
                        break;
                    }
                }
                rep0 <<= ALIGN_BITS;
                symbol = 0;
                offset = 1;
                sequence = SEQ_ALIGN;
            }
            SEQ_ALIGN => {
                loop {
                    bit!(
                        decoder_pos_align_prob(coder, offset + symbol),
                        SEQ_ALIGN,
                        {},
                        { symbol += offset }
                    );
                    offset <<= 1;
                    if offset >= ALIGN_SIZE {
                        break;
                    }
                }
                rep0 = rep0.wrapping_add(symbol);
                if rep0 == UINT32_MAX {
                    if !(*coder).eopm_is_valid {
                        finish!(LZMA_DATA_ERROR);
                    }
                    sequence = SEQ_EOPM;
                    continue;
                }
                if !is_distance_valid!(rep0) {
                    finish!(LZMA_DATA_ERROR);
                }
                sequence = SEQ_COPY;
            }
            SEQ_EOPM => {
                normalize!(SEQ_EOPM);
                finish!(if code == 0 {
                    LZMA_STREAM_END
                } else {
                    LZMA_DATA_ERROR
                });
            }
            SEQ_IS_REP0 => {
                bit!(
                    decoder_is_rep0_prob(coder, state),
                    SEQ_IS_REP0,
                    { sequence = SEQ_IS_REP0_LONG },
                    { sequence = SEQ_IS_REP1 }
                );
            }
            SEQ_IS_REP0_LONG => {
                bit!(
                    decoder_is_rep0_long_row(coder, state).add(pos_state as usize),
                    SEQ_IS_REP0_LONG,
                    {
                        state = if state < LIT_STATES {
                            STATE_LIT_SHORTREP
                        } else {
                            STATE_NONLIT_REP
                        };
                        sequence = SEQ_SHORTREP;
                    },
                    {
                        state = state_after_long_rep(state) as u32;
                        sequence = SEQ_REP_LEN_CHOICE;
                    }
                );
            }
            SEQ_SHORTREP => {
                put!(byte_at!(rep0), SEQ_SHORTREP);
                sequence = SEQ_IS_MATCH;
            }
            SEQ_IS_REP1 => {
                bit!(
                    decoder_is_rep1_prob(coder, state),
                    SEQ_IS_REP1,
                    {
                        (rep0, rep1) = (rep1, rep0);
                        state = state_after_long_rep(state) as u32;
                        sequence = SEQ_REP_LEN_CHOICE;
                    },
                    { sequence = SEQ_IS_REP2 }
                );
            }
            SEQ_IS_REP2 => {
                bit!(
                    decoder_is_rep2_prob(coder, state),
                    SEQ_IS_REP2,
                    { (rep0, rep1, rep2) = (rep2, rep0, rep1) },
                    { (rep0, rep1, rep2, rep3) = (rep3, rep0, rep1, rep2) }
                );
                state = state_after_long_rep(state) as u32;
                sequence = SEQ_REP_LEN_CHOICE;
            }
            SEQ_COPY => {
                copy!();
                sequence = SEQ_IS_MATCH;
            }
            _ => finish!(LZMA_PROG_ERROR),
        }
    };
    (*dictptr).pos = dict_pos;
    (*dictptr).full = dict_full(dictptr);
    let used = ptr.offset_from_unsigned(input.add(*in_pos));
    (*coder).is_dense = dict_pos - dict_start > DENSE_OUTPUT * used as size_t;
    (*coder).rc.range = range;
    (*coder).rc.code = code;
    *in_pos = ptr.offset_from_unsigned(input);
    (*coder).sequence = out_sequence;
    (*coder).state = state as lzma_lzma_state;
    (*coder).rep0 = rep0;
    (*coder).rep1 = rep1;
    (*coder).rep2 = rep2;
    (*coder).rep3 = rep3;
    (*coder).symbol = symbol;
    (*coder).limit = limit;
    (*coder).offset = offset;
    (*coder).len = len;
    set_probs(&mut *coder, probs);
    if (*coder).uncompressed_size != LZMA_VLI_UNKNOWN {
        (*coder).uncompressed_size -= (dict_pos - dict_start) as lzma_vli;
        if (*coder).uncompressed_size == 0
            && ret == LZMA_OK
            && (out_sequence == SEQ_LITERAL_WRITE
                || out_sequence == SEQ_SHORTREP
                || out_sequence == SEQ_COPY)
        {
            ret = LZMA_DATA_ERROR;
        }
    }
    if ret == LZMA_STREAM_END {
        (*coder).rc.range = UINT32_MAX;
        (*coder).rc.code = 0;
        (*coder).rc.init_bytes_left = 5;
        (*coder).sequence = SEQ_IS_MATCH;
    }
    ret
}
