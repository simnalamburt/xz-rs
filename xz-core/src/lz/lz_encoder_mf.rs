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
// smallest one is left out because prefetching it does not help.

/// # Safety
/// `cur` must be readable for `LZ_PF_OFF + 3` bytes.
#[inline(always)]
unsafe fn hash_3_prefetch(mf: *const lzma_mf, cur: *const u8) {
    if LZ_PF_OFF != 0 {
        let [_, main] = hash_3_indices(cur.add(LZ_PF_OFF as usize), (*mf).hash_mask);
        prefetch((*mf).hash, main);
    }
}

/// # Safety
/// `cur` must be readable for `LZ_PF_OFF + 4` bytes.
#[inline(always)]
unsafe fn hash_4_prefetch(hash: *const u32, hash_mask: u32, cur: *const u8) {
    if LZ_PF_OFF != 0 {
        let [_, hash_3, main] = hash_4_indices(cur.add(LZ_PF_OFF as usize), hash_mask);
        prefetch(hash, hash_3);
        prefetch(hash, main);
    }
}

/// The buckets of the first three bytes at `cur` in the tables for two and for
/// three bytes.
///
/// # Safety
/// `cur` must be readable for three bytes.
#[inline(always)]
unsafe fn hash_3_indices(cur: *const u8, hash_mask: u32) -> [u32; 2] {
    let temp = lzma_crc32_table[0][*cur as usize] ^ *cur.add(1) as u32;
    let hash_value = (temp ^ (*cur.add(2) as u32) << 8) & hash_mask;
    [temp & HASH_2_MASK as u32, FIX_3_HASH_SIZE + hash_value]
}

/// The buckets of the first four bytes at `cur` in the tables for two, three and
/// four bytes.
///
/// # Safety
/// `cur` must be readable for four bytes.
#[inline(always)]
unsafe fn hash_4_indices(cur: *const u8, hash_mask: u32) -> [u32; 3] {
    let temp = lzma_crc32_table[0][*cur as usize] ^ *cur.add(1) as u32;
    let temp2 = temp ^ (*cur.add(2) as u32) << 8;
    let hash_value = (temp2 ^ lzma_crc32_table[0][*cur.add(3) as usize] << 5) & hash_mask;
    [
        temp & HASH_2_MASK as u32,
        FIX_3_HASH_SIZE + (temp2 & HASH_3_MASK as u32),
        FIX_4_HASH_SIZE + hash_value,
    ]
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
/// Writes to the hash buckets that the first `size` bytes in the buffer will use.
///
/// The operating system gives the zeroed table its memory page by page. The match
/// finders read a bucket before they write it, so that a new page costs two page
/// faults: the read maps a shared page of zeros, and the write replaces it. With
/// small inputs most of the time goes there. With eight times as many positions as
/// pages, few pages are left that the rest of the input would be the first to use.
///
/// # Safety
/// The first `size` bytes of the buffer must be initialized, and the hash table
/// must still be all [`EMPTY_HASH_VALUE`].
pub unsafe fn lzma_mf_touch_hash(mf: *mut lzma_mf, size: size_t) {
    const PAGE: u32 = 4096 / core::mem::size_of::<u32>() as u32;
    let positions_max = ((*mf).hash_count / PAGE) as usize * 8;
    let hash_mask = (*mf).hash_mask;
    // The value is there already, and a plain write of it could be left out by the
    // compiler.
    let touch = |index: u32| {
        (*mf)
            .hash
            .add(index as usize)
            .write_volatile(EMPTY_HASH_VALUE)
    };
    // The tables for fewer bytes come before the largest one.
    match (*mf).hash_count - (hash_mask + 1) {
        FIX_3_HASH_SIZE => {
            for i in 0..size.saturating_sub(2).min(positions_max) {
                for index in hash_3_indices((*mf).buffer.add(i), hash_mask) {
                    touch(index);
                }
            }
        }
        FIX_4_HASH_SIZE => {
            for i in 0..size.saturating_sub(3).min(positions_max) {
                for index in hash_4_indices((*mf).buffer.add(i), hash_mask) {
                    touch(index);
                }
            }
        }
        _ => {}
    }
}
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
/// The hash chain match finders skip positions with this loop.
///
/// `index` computes the indices in `hash` for the `N` hash values of a position
/// from its first `BYTES` bytes. The last one has the chain.
///
/// The buckets are prefetched `LZ_PF_OFF` positions ahead, which takes the
/// indices of that position. Long matches keep them until the loop gets there
/// instead of computing them once more.
#[inline(always)]
unsafe fn hc_skip<const N: usize, const BYTES: u32>(
    mf: *mut lzma_mf,
    amount: u32,
    index: impl Fn(*const u8) -> [u32; N],
) {
    const AHEAD: usize = LZ_PF_OFF as usize;

    // The positions at the end of the input that are too short to be hashed wait
    // for more input.
    let avail = mf_avail(mf);
    let hashed = core::cmp::min(amount, avail.saturating_sub(BYTES - 1));

    let hash = (*mf).hash;
    let son = (*mf).son;
    let cyclic_size = (*mf).cyclic_size;
    let mut cur: *const u8 = mf_ptr(mf);
    let mut pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut cyclic_pos = (*mf).cyclic_pos;

    let mut insert = |indices: [u32; N]| {
        let cur_match = *hash.add(indices[N - 1] as usize);
        for bucket in indices {
            *hash.add(bucket as usize) = pos;
        }
        *son.add(cyclic_pos as usize) = cur_match;

        pos = pos.wrapping_add(1);
        cyclic_pos += 1;
        if cyclic_pos == cyclic_size {
            cyclic_pos = 0;
        }
        if pos == MUST_NORMALIZE_POS {
            (*mf).read_pos = pos.wrapping_sub((*mf).offset);
            normalize(mf);
            pos = (*mf).read_pos.wrapping_add((*mf).offset);
        }
    };

    let mut left = hashed;
    if AHEAD != 0 && left >= 32 {
        let mut kept = [[0; N]; 4];
        const { assert!(AHEAD <= 4) };
        for (ahead, indices) in kept.iter_mut().enumerate().take(AHEAD) {
            *indices = index(cur.add(ahead));
        }
        let mut slot = 0;
        while left > AHEAD as u32 {
            let indices = kept[slot];
            let next = index(cur.add(AHEAD));
            for &bucket in &next[1..] {
                prefetch(hash, bucket);
            }
            kept[slot] = next;
            slot = (slot + 1) % AHEAD.max(1);
            insert(indices);
            cur = cur.add(1);
            left -= 1;
        }
    }
    while left > 0 {
        insert(index(cur));
        if AHEAD != 0 {
            for &bucket in &index(cur.add(AHEAD))[1..] {
                prefetch(hash, bucket);
            }
        }
        cur = cur.add(1);
        left -= 1;
    }

    let waiting = amount - hashed;
    (*mf).cyclic_pos = cyclic_pos;
    (*mf).read_pos = pos.wrapping_sub((*mf).offset) + waiting;
    (*mf).pending += waiting;
}

#[inline]
pub(crate) unsafe fn lzma_mf_hc3_skip(mf: *mut lzma_mf, amount: u32) {
    let hash_mask = (*mf).hash_mask;
    hc_skip::<2, 3>(mf, amount, |cur| hash_3_indices(cur, hash_mask));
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
pub(crate) unsafe fn lzma_mf_hc4_skip(mf: *mut lzma_mf, amount: u32) {
    let hash_mask = (*mf).hash_mask;
    hc_skip::<3, 4>(mf, amount, |cur| hash_4_indices(cur, hash_mask));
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
/// Returns the distance of the match that was `len_limit` bytes long, or zero if none was.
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
) -> u32 {
    let mut ptr0: *mut u32 = son.offset((cyclic_pos << 1) as isize).offset(1);
    let mut ptr1: *mut u32 = son.offset((cyclic_pos << 1) as isize);
    let mut len0: u32 = 0;
    let mut len1: u32 = 0;
    loop {
        let delta: u32 = pos - cur_match;
        if depth == 0 || delta >= cyclic_size {
            *ptr0 = EMPTY_HASH_VALUE;
            *ptr1 = EMPTY_HASH_VALUE;
            return 0;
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
                return delta;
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
/// Adds `amount` positions to the hash tables and the binary tree. `BYTES` and
/// `index` are like in [`hc_skip`].
#[inline(always)]
unsafe fn bt_skip<const N: usize, const BYTES: u32>(
    mf: *mut lzma_mf,
    amount: u32,
    index: impl Fn(*const u8) -> [u32; N],
) {
    debug_assert!(amount > 0);
    let hash = (*mf).hash;
    let son = (*mf).son;
    let cyclic_size = (*mf).cyclic_size;
    let depth = (*mf).depth;
    let nice_len = (*mf).nice_len;
    let flushing = (*mf).action == LZMA_SYNC_FLUSH;

    let mut cur: *const u8 = mf_ptr(mf);
    let mut avail: u32 = mf_avail(mf);
    let mut pos: u32 = (*mf).read_pos.wrapping_add((*mf).offset);
    let mut cyclic_pos = (*mf).cyclic_pos;
    // The distance of a match that was `len_limit` bytes long at the previous
    // position, or zero. At this position it is known to lack at most one byte of it.
    let mut full_delta: u32 = 0;
    let mut left = amount;

    while left > 0 {
        let len_limit = core::cmp::min(nice_len, avail);
        if len_limit < nice_len && (len_limit < BYTES || flushing) {
            // The remaining positions have even fewer bytes after them.
            break;
        }

        let indices = index(cur);
        let cur_match: u32 = *hash.add(indices[N - 1] as usize);
        for bucket in indices {
            *hash.add(bucket as usize) = pos;
        }
        if N > 1 && LZ_PF_OFF != 0 {
            for &bucket in &index(cur.add(LZ_PF_OFF as usize))[1..] {
                prefetch(hash, bucket);
            }
        }

        let delta = pos - cur_match;
        let last = cur.add(len_limit as usize - 1);
        if delta == full_delta && *last == *last.sub(delta as usize) {
            // What bt_skip_func would do after it compared all the bytes.
            let pair_index = if delta > cyclic_pos {
                cyclic_pos + cyclic_size - delta
            } else {
                cyclic_pos - delta
            };
            let pair = son.add(pair_index as usize * 2);
            let new_pair = son.add(cyclic_pos as usize * 2);
            *new_pair = *pair;
            *new_pair.add(1) = *pair.add(1);
        } else {
            full_delta = bt_skip_func(
                len_limit,
                pos,
                cur,
                cur_match,
                depth,
                son,
                cyclic_pos,
                cyclic_size,
            );
        }

        cur = cur.add(1);
        avail -= 1;
        left -= 1;
        pos = pos.wrapping_add(1);
        cyclic_pos += 1;
        if cyclic_pos == cyclic_size {
            cyclic_pos = 0;
        }
        if pos == MUST_NORMALIZE_POS {
            (*mf).read_pos = pos.wrapping_sub((*mf).offset);
            normalize(mf);
            pos = (*mf).read_pos.wrapping_add((*mf).offset);
        }
    }

    (*mf).cyclic_pos = cyclic_pos;
    (*mf).read_pos = pos.wrapping_sub((*mf).offset) + left;
    (*mf).pending += left;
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
pub(crate) unsafe fn lzma_mf_bt2_skip(mf: *mut lzma_mf, amount: u32) {
    bt_skip::<1, 2>(mf, amount, |cur| [*cur as u32 | (*cur.add(1) as u32) << 8]);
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
pub(crate) unsafe fn lzma_mf_bt3_skip(mf: *mut lzma_mf, amount: u32) {
    let hash_mask = (*mf).hash_mask;
    bt_skip::<2, 3>(mf, amount, |cur| hash_3_indices(cur, hash_mask));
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
pub(crate) unsafe fn lzma_mf_bt4_skip(mf: *mut lzma_mf, amount: u32) {
    let hash_mask = (*mf).hash_mask;
    bt_skip::<3, 4>(mf, amount, |cur| hash_4_indices(cur, hash_mask));
}
