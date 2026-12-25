use crate::check::crc32_fast::lzma_crc32_table;
use crate::types::*;
pub const HASH_2_MASK: c_uint = HASH_2_SIZE.wrapping_sub(1);
pub const HASH_3_MASK: c_uint = HASH_3_SIZE.wrapping_sub(1);
pub const FIX_3_HASH_SIZE: c_uint = 1u32 << 10;
pub const FIX_4_HASH_SIZE: c_uint = HASH_2_SIZE.wrapping_add(HASH_3_SIZE);

/// How many positions ahead the hash buckets are prefetched. The match finders
/// read this many bytes past the ones they hash, so the buffer keeps
/// `LZ_EXTRA_SIZE` initialized bytes after its data. Zero where stable Rust
/// offers no way to prefetch.
#[cfg(any(
    target_arch = "x86_64",
    all(target_arch = "x86", target_feature = "sse"),
    target_arch = "aarch64"
))]
pub(crate) const LZ_PF_OFF: u32 = 4;
#[cfg(not(any(
    target_arch = "x86_64",
    all(target_arch = "x86", target_feature = "sse"),
    target_arch = "aarch64"
)))]
pub(crate) const LZ_PF_OFF: u32 = 0;

/// Hints that `hash[index]` is read soon.
///
/// # Safety
/// `index` must be inside of the table that `hash` points to.
#[inline(always)]
unsafe fn prefetch(hash: *const u32, index: u32) {
    let bucket = hash.offset(index as isize);
    #[cfg(target_arch = "x86_64")]
    {
        use core::arch::x86_64::{_MM_HINT_T0, _mm_prefetch};
        _mm_prefetch::<_MM_HINT_T0>(bucket as *const i8);
    }
    #[cfg(all(target_arch = "x86", target_feature = "sse"))]
    {
        use core::arch::x86::{_MM_HINT_T0, _mm_prefetch};
        _mm_prefetch::<_MM_HINT_T0>(bucket as *const i8);
    }
    // core::arch has no stable prefetch for AArch64 yet. Miri runs no asm.
    #[cfg(all(target_arch = "aarch64", not(miri)))]
    core::arch::asm!(
        "prfm pldl1keep, [{bucket}]",
        bucket = in(reg) bucket,
        options(nostack, preserves_flags, readonly),
    );
    let _ = bucket;
}

// The two functions below prefetch the buckets that the match finder needs
// `LZ_PF_OFF` positions later. The largest table matters the most, and the
// smallest one is left out because prefetching it does not help. They must
// follow the hash calculations of the match finders: a difference would only
// show as lost speed.

/// # Safety
/// `cur` must be readable for `LZ_PF_OFF + 3` bytes.
#[inline(always)]
unsafe fn hash_3_prefetch(mf: *const lzma_mf, cur: *const u8) {
    if LZ_PF_OFF == 0 {
        return;
    }
    let cur = cur.offset(LZ_PF_OFF as isize);
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let hash_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & (*mf).hash_mask;
    prefetch((*mf).hash, FIX_3_HASH_SIZE + hash_value);
}

/// # Safety
/// `cur` must be readable for `LZ_PF_OFF + 4` bytes.
#[inline(always)]
unsafe fn hash_4_prefetch(hash: *const u32, hash_mask: u32, cur: *const u8) {
    if LZ_PF_OFF == 0 {
        return;
    }
    let cur = cur.offset(LZ_PF_OFF as isize);
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let temp2: u32 = temp ^ (*cur.offset(2) as u32) << 8;
    let hash_3_value: u32 = temp2 & HASH_3_MASK as u32;
    let hash_value: u32 = (temp2 ^ lzma_crc32_table[0][*cur.offset(3) as usize] << 5) & hash_mask;
    prefetch(hash, FIX_3_HASH_SIZE + hash_3_value);
    prefetch(hash, FIX_4_HASH_SIZE + hash_value);
}
#[inline]
pub unsafe fn lzma_mf_find(mf: *mut lzma_mf, count_ptr: *mut u32, matches: *mut lzma_match) -> u32 {
    lzma_mf_find_raw(mf, count_ptr, matches, (*mf).find)
}

#[inline(always)]
pub unsafe fn lzma_mf_find_raw(
    mf: *mut lzma_mf,
    count_ptr: *mut u32,
    matches: *mut lzma_match,
    find: unsafe fn(*mut lzma_mf, *mut lzma_match) -> u32,
) -> u32 {
    let count: u32 = find(mf, matches) as u32;
    let mut len_best: u32 = 0;
    if count > 0 {
        len_best = (*matches.offset((count - 1) as isize)).len;
        if len_best == (*mf).nice_len {
            let mut limit: u32 = mf_avail(mf) + 1;
            if limit > (*mf).match_len_max {
                limit = (*mf).match_len_max;
            }
            let p1: *const u8 = mf_ptr(mf).offset(-1);
            let p2: *const u8 = p1
                .offset(-((*matches.offset((count - 1) as isize)).dist as isize))
                .offset(-1);
            len_best = lzma_memcmplen(p1, p2, len_best, limit);
        }
    }
    *count_ptr = count;
    (*mf).read_ahead += 1;
    len_best
}
pub const EMPTY_HASH_VALUE: u32 = 0;
pub const MUST_NORMALIZE_POS: c_uint = UINT32_MAX;
#[cold]
#[inline(never)]
unsafe fn normalize(mf: *mut lzma_mf) {
    let subvalue: u32 = MUST_NORMALIZE_POS.wrapping_sub((*mf).cyclic_size);
    let mut i: u32 = 0;
    while i < (*mf).hash_count {
        if *(*mf).hash.offset(i as isize) <= subvalue {
            *(*mf).hash.offset(i as isize) = EMPTY_HASH_VALUE;
        } else {
            *(*mf).hash.offset(i as isize) =
                (*(*mf).hash.offset(i as isize)).wrapping_sub(subvalue);
        }
        i += 1;
    }
    let mut i_0: u32 = 0;
    while i_0 < (*mf).sons_count {
        if *(*mf).son.offset(i_0 as isize) <= subvalue {
            *(*mf).son.offset(i_0 as isize) = EMPTY_HASH_VALUE;
        } else {
            *(*mf).son.offset(i_0 as isize) =
                (*(*mf).son.offset(i_0 as isize)).wrapping_sub(subvalue);
        }
        i_0 += 1;
    }
    (*mf).offset = (*mf).offset.wrapping_sub(subvalue);
}
#[inline(always)]
unsafe fn move_pos(mf: *mut lzma_mf) {
    (*mf).cyclic_pos = (*mf).cyclic_pos.wrapping_add(1);
    if (*mf).cyclic_pos == (*mf).cyclic_size {
        (*mf).cyclic_pos = 0;
    }
    (*mf).read_pos += 1;
    if (*mf).read_pos.wrapping_add((*mf).offset) == 4294967295 {
        normalize(mf);
    }
}
#[inline(always)]
unsafe fn move_pending(mf: *mut lzma_mf) {
    (*mf).read_pos += 1;
    (*mf).pending += 1;
}
#[inline]
unsafe fn hc_find_func(
    len_limit: u32,
    pos: u32,
    cur: *const u8,
    mut cur_match: u32,
    mut depth: u32,
    son: *mut u32,
    cyclic_pos: u32,
    cyclic_size: u32,
    mut matches: *mut lzma_match,
    mut len_best: u32,
) -> *mut lzma_match {
    *son.offset(cyclic_pos as isize) = cur_match;
    loop {
        let delta: u32 = pos.wrapping_sub(cur_match);
        if depth == 0 || delta >= cyclic_size {
            return matches;
        }
        depth -= 1;
        let pb: *const u8 = cur.offset(-(delta as isize));
        cur_match = *son.offset(
            cyclic_pos
                .wrapping_sub(delta)
                .wrapping_add(if delta > cyclic_pos { cyclic_size } else { 0 })
                as isize,
        );
        if *pb.offset(len_best as isize) == *cur.offset(len_best as isize) && *pb == *cur {
            let len: u32 = lzma_memcmplen(pb, cur, 1, len_limit);
            if len_best < len {
                len_best = len;
                (*matches).len = len;
                (*matches).dist = delta - 1;
                matches = matches.offset(1);
                if len == len_limit {
                    return matches;
                }
            }
        }
    }
}
#[inline]
pub(crate) unsafe fn lzma_mf_hc3_find(mf: *mut lzma_mf, matches: *mut lzma_match) -> u32 {
    let mut len_limit: u32 = mf_avail(mf);
    if (*mf).nice_len <= len_limit {
        len_limit = (*mf).nice_len;
    } else if len_limit < 3 || false && (*mf).action == LZMA_SYNC_FLUSH {
        move_pending(mf);
        return 0;
    }
    let cur: *const u8 = mf_ptr(mf);
    let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut matches_count: u32 = 0;
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let hash_2_value: u32 = temp & HASH_2_MASK as u32;
    let hash_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & (*mf).hash_mask;
    let delta2: u32 = pos.wrapping_sub(*(*mf).hash.offset(hash_2_value as isize));
    let cur_match: u32 = *(*mf)
        .hash
        .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize);
    *(*mf).hash.offset(hash_2_value as isize) = pos;
    *(*mf)
        .hash
        .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize) = pos;
    hash_3_prefetch(mf, cur);
    let mut len_best: u32 = 2;
    if delta2 < (*mf).cyclic_size && *cur.offset(-(delta2 as isize)) == *cur {
        len_best = lzma_memcmplen(cur.offset(-(delta2 as isize)), cur, len_best, len_limit);
        (*matches).len = len_best;
        (*matches).dist = delta2 - 1;
        matches_count = 1;
        if len_best == len_limit {
            *(*mf).son.offset((*mf).cyclic_pos as isize) = cur_match;
            move_pos(mf);
            return 1;
        }
    }
    matches_count = hc_find_func(
        len_limit,
        pos,
        cur,
        cur_match,
        (*mf).depth,
        (*mf).son,
        (*mf).cyclic_pos,
        (*mf).cyclic_size,
        matches.offset(matches_count as isize),
        len_best,
    )
    .offset_from(matches) as u32;
    move_pos(mf);
    matches_count
}
#[inline]
pub(crate) unsafe fn lzma_mf_hc3_skip(mf: *mut lzma_mf, mut amount: u32) {
    loop {
        if mf_avail(mf) < 3 {
            move_pending(mf);
        } else {
            let cur: *const u8 = mf_ptr(mf);
            let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
            let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
            let hash_2_value: u32 = temp & HASH_2_MASK as u32;
            let hash_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & (*mf).hash_mask;
            let cur_match: u32 = *(*mf)
                .hash
                .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize);
            *(*mf).hash.offset(hash_2_value as isize) = pos;
            *(*mf)
                .hash
                .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize) = pos;
            hash_3_prefetch(mf, cur);
            *(*mf).son.offset((*mf).cyclic_pos as isize) = cur_match;
            move_pos(mf);
        }
        amount -= 1;
        if amount == 0 {
            break;
        }
    }
}
#[inline]
pub(crate) unsafe fn lzma_mf_hc4_find(mf: *mut lzma_mf, matches: *mut lzma_match) -> u32 {
    let mut len_limit: u32 = mf_avail(mf);
    if (*mf).nice_len <= len_limit {
        len_limit = (*mf).nice_len;
    } else if len_limit < 4 || false && (*mf).action == LZMA_SYNC_FLUSH {
        move_pending(mf);
        return 0;
    }
    let cur: *const u8 = mf_ptr(mf);
    let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut matches_count: u32 = 0;
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let hash_2_value: u32 = temp & HASH_2_MASK as u32;
    let hash_3_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & HASH_3_MASK as u32;
    let hash_value: u32 =
        (temp ^ (*cur.offset(2) as u32) << 8 ^ lzma_crc32_table[0][*cur.offset(3) as usize] << 5)
            & (*mf).hash_mask;
    let hash = (*mf).hash;
    let son = (*mf).son;
    let cyclic_pos = (*mf).cyclic_pos;
    let depth = (*mf).depth;
    let cyclic_size = (*mf).cyclic_size;
    let hash_3_index = FIX_3_HASH_SIZE as u32 + hash_3_value;
    let hash_4_index = FIX_4_HASH_SIZE as u32 + hash_value;
    let mut delta2: u32 = pos.wrapping_sub(*hash.offset(hash_2_value as isize));
    let delta3: u32 = pos.wrapping_sub(*hash.offset(hash_3_index as isize));
    let cur_match: u32 = *hash.offset(hash_4_index as isize);
    *hash.offset(hash_2_value as isize) = pos;
    *hash.offset(hash_3_index as isize) = pos;
    *hash.offset(hash_4_index as isize) = pos;
    hash_4_prefetch(hash, (*mf).hash_mask, cur);
    let mut len_best: u32 = 1;
    if delta2 < (*mf).cyclic_size && *cur.offset(-(delta2 as isize)) == *cur {
        len_best = 2;
        (*matches).len = 2;
        (*matches).dist = delta2 - 1;
        matches_count = 1;
    }
    if delta2 != delta3 && delta3 < (*mf).cyclic_size && *cur.offset(-(delta3 as isize)) == *cur {
        len_best = 3;
        (*matches.offset(matches_count as isize)).dist = delta3 - 1;
        matches_count += 1;
        delta2 = delta3;
    }
    if matches_count != 0 {
        len_best = lzma_memcmplen(cur.offset(-(delta2 as isize)), cur, len_best, len_limit);
        (*matches.offset((matches_count - 1) as isize)).len = len_best;
        if len_best == len_limit {
            *son.offset(cyclic_pos as isize) = cur_match;
            move_pos(mf);
            return matches_count;
        }
    }
    if len_best < 3 {
        len_best = 3;
    }
    matches_count = hc_find_func(
        len_limit,
        pos,
        cur,
        cur_match,
        depth,
        son,
        cyclic_pos,
        cyclic_size,
        matches.offset(matches_count as isize),
        len_best,
    )
    .offset_from(matches) as u32;
    move_pos(mf);
    matches_count
}
#[inline]
pub(crate) unsafe fn lzma_mf_hc4_skip(mf: *mut lzma_mf, mut amount: u32) {
    loop {
        if mf_avail(mf) < 4 {
            move_pending(mf);
        } else {
            let cur: *const u8 = mf_ptr(mf);
            let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
            let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
            let hash_2_value: u32 = temp & HASH_2_MASK as u32;
            let hash_3_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & HASH_3_MASK as u32;
            let hash_value: u32 = (temp
                ^ (*cur.offset(2) as u32) << 8
                ^ lzma_crc32_table[0][*cur.offset(3) as usize] << 5)
                & (*mf).hash_mask;
            let hash = (*mf).hash;
            let hash_3_index = FIX_3_HASH_SIZE as u32 + hash_3_value;
            let hash_4_index = FIX_4_HASH_SIZE as u32 + hash_value;
            let cur_match: u32 = *hash.offset(hash_4_index as isize);
            *hash.offset(hash_2_value as isize) = pos;
            *hash.offset(hash_3_index as isize) = pos;
            *hash.offset(hash_4_index as isize) = pos;
            hash_4_prefetch(hash, (*mf).hash_mask, cur);
            *(*mf).son.offset((*mf).cyclic_pos as isize) = cur_match;
            move_pos(mf);
        }
        amount -= 1;
        if amount == 0 {
            break;
        }
    }
}
#[inline]
unsafe fn bt_find_func(
    len_limit: u32,
    pos: u32,
    cur: *const u8,
    mut cur_match: u32,
    mut depth: u32,
    son: *mut u32,
    cyclic_pos: u32,
    cyclic_size: u32,
    mut matches: *mut lzma_match,
    mut len_best: u32,
) -> *mut lzma_match {
    let mut ptr0: *mut u32 = son.offset((cyclic_pos << 1) as isize).offset(1);
    let mut ptr1: *mut u32 = son.offset((cyclic_pos << 1) as isize);
    let mut len0: u32 = 0;
    let mut len1: u32 = 0;
    loop {
        let delta: u32 = pos - cur_match;
        if depth == 0 || delta >= cyclic_size {
            *ptr0 = EMPTY_HASH_VALUE;
            *ptr1 = EMPTY_HASH_VALUE;
            return matches;
        }
        depth -= 1;
        let pair_index = if delta > cyclic_pos {
            cyclic_pos + cyclic_size - delta
        } else {
            cyclic_pos - delta
        };
        let pair: *mut u32 = son.offset((pair_index << 1) as isize);
        let pb: *const u8 = cur.offset(-(delta as isize));
        let mut len: u32 = if len0 < len1 { len0 } else { len1 };
        if *pb.offset(len as isize) == *cur.offset(len as isize) {
            len = lzma_memcmplen(pb, cur, len + 1, len_limit);
            if len_best < len {
                len_best = len;
                (*matches).len = len;
                (*matches).dist = delta - 1;
                matches = matches.offset(1);
                if len == len_limit {
                    *ptr1 = *pair;
                    *ptr0 = *pair.offset(1);
                    return matches;
                }
            }
        }
        if (*pb.offset(len as isize)) < *cur.offset(len as isize) {
            *ptr1 = cur_match;
            ptr1 = pair.offset(1);
            cur_match = *ptr1;
            len1 = len;
        } else {
            *ptr0 = cur_match;
            ptr0 = pair;
            cur_match = *ptr0;
            len0 = len;
        }
    }
}
#[inline]
unsafe fn bt_skip_func(
    len_limit: u32,
    pos: u32,
    cur: *const u8,
    mut cur_match: u32,
    mut depth: u32,
    son: *mut u32,
    cyclic_pos: u32,
    cyclic_size: u32,
) {
    let mut ptr0: *mut u32 = son.offset((cyclic_pos << 1) as isize).offset(1);
    let mut ptr1: *mut u32 = son.offset((cyclic_pos << 1) as isize);
    let mut len0: u32 = 0;
    let mut len1: u32 = 0;
    loop {
        let delta: u32 = pos - cur_match;
        if depth == 0 || delta >= cyclic_size {
            *ptr0 = EMPTY_HASH_VALUE;
            *ptr1 = EMPTY_HASH_VALUE;
            return;
        }
        depth -= 1;
        let pair_index = if delta > cyclic_pos {
            cyclic_pos + cyclic_size - delta
        } else {
            cyclic_pos - delta
        };
        let pair: *mut u32 = son.offset((pair_index << 1) as isize);
        let pb: *const u8 = cur.offset(-(delta as isize));
        let mut len: u32 = if len0 < len1 { len0 } else { len1 };
        if *pb.offset(len as isize) == *cur.offset(len as isize) {
            len = lzma_memcmplen(pb, cur, len + 1, len_limit);
            if len == len_limit {
                *ptr1 = *pair;
                *ptr0 = *pair.offset(1);
                return;
            }
        }
        if (*pb.offset(len as isize)) < *cur.offset(len as isize) {
            *ptr1 = cur_match;
            ptr1 = pair.offset(1);
            cur_match = *ptr1;
            len1 = len;
        } else {
            *ptr0 = cur_match;
            ptr0 = pair;
            cur_match = *ptr0;
            len0 = len;
        }
    }
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt2_find(mf: *mut lzma_mf, matches: *mut lzma_match) -> u32 {
    let mut len_limit: u32 = mf_avail(mf);
    if (*mf).nice_len <= len_limit {
        len_limit = (*mf).nice_len;
    } else if len_limit < 2 || true && (*mf).action == LZMA_SYNC_FLUSH {
        move_pending(mf);
        return 0;
    }
    let cur: *const u8 = mf_ptr(mf);
    let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut matches_count: u32 = 0;
    let hash_value: u32 = *cur as u32 | (*cur.offset(1) as u32) << 8;
    let cur_match: u32 = *(*mf).hash.offset(hash_value as isize);
    *(*mf).hash.offset(hash_value as isize) = pos;
    matches_count = bt_find_func(
        len_limit,
        pos,
        cur,
        cur_match,
        (*mf).depth,
        (*mf).son,
        (*mf).cyclic_pos,
        (*mf).cyclic_size,
        matches.offset(matches_count as isize),
        1,
    )
    .offset_from(matches) as u32;
    move_pos(mf);
    matches_count
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt2_skip(mf: *mut lzma_mf, mut amount: u32) {
    loop {
        let avail: u32 = mf_avail(mf);
        if avail < (*mf).nice_len && (avail < 2 || (*mf).action == LZMA_SYNC_FLUSH) {
            move_pending(mf);
        } else {
            let len_limit: u32 = core::cmp::min(avail, (*mf).nice_len);
            let cur: *const u8 = mf_ptr(mf);
            let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
            let hash_value: u32 = *cur as u32 | (*cur.offset(1) as u32) << 8;
            let cur_match: u32 = *(*mf).hash.offset(hash_value as isize);
            *(*mf).hash.offset(hash_value as isize) = pos;
            bt_skip_func(
                len_limit,
                pos,
                cur,
                cur_match,
                (*mf).depth,
                (*mf).son,
                (*mf).cyclic_pos,
                (*mf).cyclic_size,
            );
            move_pos(mf);
        }
        amount -= 1;
        if amount == 0 {
            break;
        }
    }
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt3_find(mf: *mut lzma_mf, matches: *mut lzma_match) -> u32 {
    let mut len_limit: u32 = mf_avail(mf);
    if (*mf).nice_len <= len_limit {
        len_limit = (*mf).nice_len;
    } else if len_limit < 3 || true && (*mf).action == LZMA_SYNC_FLUSH {
        move_pending(mf);
        return 0;
    }
    let cur: *const u8 = mf_ptr(mf);
    let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut matches_count: u32 = 0;
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let hash_2_value: u32 = temp & HASH_2_MASK as u32;
    let hash_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & (*mf).hash_mask;
    let delta2: u32 = pos.wrapping_sub(*(*mf).hash.offset(hash_2_value as isize));
    let cur_match: u32 = *(*mf)
        .hash
        .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize);
    *(*mf).hash.offset(hash_2_value as isize) = pos;
    *(*mf)
        .hash
        .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize) = pos;
    hash_3_prefetch(mf, cur);
    let mut len_best: u32 = 2;
    if delta2 < (*mf).cyclic_size && *cur.offset(-(delta2 as isize)) == *cur {
        len_best = lzma_memcmplen(cur, cur.offset(-(delta2 as isize)), len_best, len_limit);
        (*matches).len = len_best;
        (*matches).dist = delta2 - 1;
        matches_count = 1;
        if len_best == len_limit {
            bt_skip_func(
                len_limit,
                pos,
                cur,
                cur_match,
                (*mf).depth,
                (*mf).son,
                (*mf).cyclic_pos,
                (*mf).cyclic_size,
            );
            move_pos(mf);
            return 1;
        }
    }
    matches_count = bt_find_func(
        len_limit,
        pos,
        cur,
        cur_match,
        (*mf).depth,
        (*mf).son,
        (*mf).cyclic_pos,
        (*mf).cyclic_size,
        matches.offset(matches_count as isize),
        len_best,
    )
    .offset_from(matches) as u32;
    move_pos(mf);
    matches_count
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt3_skip(mf: *mut lzma_mf, mut amount: u32) {
    loop {
        let avail: u32 = mf_avail(mf);
        if avail < (*mf).nice_len && (avail < 3 || (*mf).action == LZMA_SYNC_FLUSH) {
            move_pending(mf);
        } else {
            let len_limit: u32 = core::cmp::min(avail, (*mf).nice_len);
            let cur: *const u8 = mf_ptr(mf);
            let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
            let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
            let hash_2_value: u32 = temp & HASH_2_MASK as u32;
            let hash_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & (*mf).hash_mask;
            let cur_match: u32 = *(*mf)
                .hash
                .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize);
            *(*mf).hash.offset(hash_2_value as isize) = pos;
            *(*mf)
                .hash
                .offset((FIX_3_HASH_SIZE as u32 + hash_value) as isize) = pos;
            hash_3_prefetch(mf, cur);
            bt_skip_func(
                len_limit,
                pos,
                cur,
                cur_match,
                (*mf).depth,
                (*mf).son,
                (*mf).cyclic_pos,
                (*mf).cyclic_size,
            );
            move_pos(mf);
        }
        amount -= 1;
        if amount == 0 {
            break;
        }
    }
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt4_find(mf: *mut lzma_mf, matches: *mut lzma_match) -> u32 {
    let mut len_limit: u32 = mf_avail(mf);
    if (*mf).nice_len <= len_limit {
        len_limit = (*mf).nice_len;
    } else if len_limit < 4 || true && (*mf).action == LZMA_SYNC_FLUSH {
        move_pending(mf);
        return 0;
    }
    let cur: *const u8 = mf_ptr(mf);
    let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut matches_count: u32 = 0;
    let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
    let hash_2_value: u32 = temp & HASH_2_MASK as u32;
    let hash_3_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & HASH_3_MASK as u32;
    let hash_value: u32 =
        (temp ^ (*cur.offset(2) as u32) << 8 ^ lzma_crc32_table[0][*cur.offset(3) as usize] << 5)
            & (*mf).hash_mask;
    let hash = (*mf).hash;
    let son = (*mf).son;
    let cyclic_pos = (*mf).cyclic_pos;
    let cyclic_size = (*mf).cyclic_size;
    let depth = (*mf).depth;
    let hash_3_index = FIX_3_HASH_SIZE as u32 + hash_3_value;
    let hash_4_index = FIX_4_HASH_SIZE as u32 + hash_value;
    let mut delta2: u32 = pos - *hash.offset(hash_2_value as isize);
    let delta3: u32 = pos - *hash.offset(hash_3_index as isize);
    let cur_match: u32 = *hash.offset(hash_4_index as isize);
    *hash.offset(hash_2_value as isize) = pos;
    *hash.offset(hash_3_index as isize) = pos;
    *hash.offset(hash_4_index as isize) = pos;
    hash_4_prefetch(hash, (*mf).hash_mask, cur);
    let mut len_best: u32 = 1;
    if delta2 < cyclic_size && *cur.offset(-(delta2 as isize)) == *cur {
        len_best = 2;
        (*matches).len = 2;
        (*matches).dist = delta2 - 1;
        matches_count = 1;
    }
    if delta2 != delta3 && delta3 < cyclic_size && *cur.offset(-(delta3 as isize)) == *cur {
        len_best = 3;
        (*matches.offset(matches_count as isize)).dist = delta3 - 1;
        matches_count += 1;
        delta2 = delta3;
    }
    if matches_count != 0 {
        len_best = lzma_memcmplen(cur, cur.offset(-(delta2 as isize)), len_best, len_limit);
        (*matches.offset((matches_count - 1) as isize)).len = len_best;
        if len_best == len_limit {
            bt_skip_func(
                len_limit,
                pos,
                cur,
                cur_match,
                depth,
                son,
                cyclic_pos,
                cyclic_size,
            );
            move_pos(mf);
            return matches_count;
        }
    }
    if len_best < 3 {
        len_best = 3;
    }
    matches_count = bt_find_func(
        len_limit,
        pos,
        cur,
        cur_match,
        depth,
        son,
        cyclic_pos,
        cyclic_size,
        matches.offset(matches_count as isize),
        len_best,
    )
    .offset_from(matches) as u32;
    move_pos(mf);
    matches_count
}
#[inline]
pub(crate) unsafe fn lzma_mf_bt4_skip(mf: *mut lzma_mf, mut amount: u32) {
    debug_assert!(amount > 0);
    loop {
        let mut len_limit: u32 = mf_avail(mf);
        if (*mf).nice_len <= len_limit {
            len_limit = (*mf).nice_len;
        } else if len_limit < 4 || (*mf).action == LZMA_SYNC_FLUSH {
            move_pending(mf);
            amount -= 1;
            if amount == 0 {
                break;
            }
            continue;
        }

        let cur: *const u8 = mf_ptr(mf);
        let pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
        let temp: u32 = lzma_crc32_table[0][*cur as usize] ^ *cur.offset(1) as u32;
        let hash_2_value: u32 = temp & HASH_2_MASK as u32;
        let hash_3_value: u32 = (temp ^ (*cur.offset(2) as u32) << 8) & HASH_3_MASK as u32;
        let hash_value: u32 = (temp
            ^ (*cur.offset(2) as u32) << 8
            ^ lzma_crc32_table[0][*cur.offset(3) as usize] << 5)
            & (*mf).hash_mask;
        let hash = (*mf).hash;
        let son = (*mf).son;
        let cyclic_pos = (*mf).cyclic_pos;
        let cyclic_size = (*mf).cyclic_size;
        let depth = (*mf).depth;
        let hash_3_index = FIX_3_HASH_SIZE as u32 + hash_3_value;
        let hash_4_index = FIX_4_HASH_SIZE as u32 + hash_value;
        let cur_match: u32 = *hash.offset(hash_4_index as isize);

        *hash.offset(hash_2_value as isize) = pos;
        *hash.offset(hash_3_index as isize) = pos;
        *hash.offset(hash_4_index as isize) = pos;
        hash_4_prefetch(hash, (*mf).hash_mask, cur);

        bt_skip_func(
            len_limit,
            pos,
            cur,
            cur_match,
            depth,
            son,
            cyclic_pos,
            cyclic_size,
        );
        move_pos(mf);

        amount -= 1;
        if amount == 0 {
            break;
        }
    }
}
