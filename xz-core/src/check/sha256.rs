use crate::types::*;

#[repr(align(16))]
struct K([u32; 64]);
static SHA256_K: K = K([
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0xfc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x6ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
]);

/// Run the compression function on `blocks` 64-byte blocks.
///
/// # Safety
/// `data` must be readable for `blocks * 64` bytes.
unsafe fn transform(state: &mut [u32; 8], data: *const u8, blocks: size_t) {
    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if std::arch::is_x86_feature_detected!("sha")
        && std::arch::is_x86_feature_detected!("ssse3")
        && std::arch::is_x86_feature_detected!("sse4.1")
    {
        // SAFETY: the detection above tests for the features.
        return x86_sha::transform(state, data, blocks);
    }

    #[cfg(all(target_arch = "aarch64", target_endian = "little"))]
    if std::arch::is_aarch64_feature_detected!("sha2") {
        // SAFETY: the detection above tests for the feature.
        return arm64_sha2::transform(state, data, blocks);
    }

    #[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
    if std::arch::is_x86_feature_detected!("bmi1") && std::arch::is_x86_feature_detected!("bmi2") {
        #[target_feature(enable = "bmi1", enable = "bmi2")]
        unsafe fn transform_bmi(state: &mut [u32; 8], data: *const u8, blocks: size_t) {
            for i in 0..blocks {
                transform_generic::<true>(state, &*data.add(i * 64).cast::<[u8; 64]>());
            }
        }

        // SAFETY: the detection above tests for the features.
        return transform_bmi(state, data, blocks);
    }

    for i in 0..blocks {
        transform_generic::<false>(state, &*data.add(i * 64).cast::<[u8; 64]>());
    }
}

/// `BMI` tells that a rotation can leave its result in another register and
/// that there is an instruction for `!x & y`. Independent rotations are
/// faster then. Without that, rotating one value step by step saves copies.
#[inline(always)]
fn transform_generic<const BMI: bool>(state: &mut [u32; 8], data: &[u8; 64]) {
    let mut w = [0u32; 16];
    for (word, bytes) in w.iter_mut().zip(data.chunks_exact(4)) {
        *word = u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    }

    let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;

    let mut bc = b ^ c;

    // One round. The caller renames the variables instead of moving the
    // values.
    macro_rules! round {
        ($a:ident $b:ident $c:ident $d:ident $e:ident $f:ident $g:ident $h:ident, $i:expr, $w:expr) => {
            $h = if BMI {
                $h.wrapping_add(SHA256_K.0[$i])
                    .wrapping_add($w)
                    .wrapping_add(!$e & $g)
                    .wrapping_add($e & $f)
                    .wrapping_add($e.rotate_right(6) ^ $e.rotate_right(11) ^ $e.rotate_right(25))
            } else {
                $h.wrapping_add(
                    ($e ^ ($e ^ $e.rotate_right(14)).rotate_right(5))
                        .rotate_right(6)
                        .wrapping_add($g ^ ($e & ($f ^ $g)))
                        .wrapping_add(SHA256_K.0[$i])
                        .wrapping_add($w),
                )
            };
            $d = $d.wrapping_add($h);
            // The majority of a, b and c. b ^ c is a ^ b of the round before.
            let ab = $a ^ $b;
            let sum = if BMI {
                $a.rotate_right(2) ^ $a.rotate_right(13) ^ $a.rotate_right(22)
            } else {
                ($a ^ ($a ^ $a.rotate_right(9)).rotate_right(11)).rotate_right(2)
            };
            $h = $h.wrapping_add(sum.wrapping_add((ab & bc) ^ $b));
            bc = ab;
        };
    }

    macro_rules! rounds16 {
        ($i:expr, $w:ident) => {
            round!(a b c d e f g h, $i, $w!(0));
            round!(h a b c d e f g, $i + 1, $w!(1));
            round!(g h a b c d e f, $i + 2, $w!(2));
            round!(f g h a b c d e, $i + 3, $w!(3));
            round!(e f g h a b c d, $i + 4, $w!(4));
            round!(d e f g h a b c, $i + 5, $w!(5));
            round!(c d e f g h a b, $i + 6, $w!(6));
            round!(b c d e f g h a, $i + 7, $w!(7));
            round!(a b c d e f g h, $i + 8, $w!(8));
            round!(h a b c d e f g, $i + 9, $w!(9));
            round!(g h a b c d e f, $i + 10, $w!(10));
            round!(f g h a b c d e, $i + 11, $w!(11));
            round!(e f g h a b c d, $i + 12, $w!(12));
            round!(d e f g h a b c, $i + 13, $w!(13));
            round!(c d e f g h a b, $i + 14, $w!(14));
            round!(b c d e f g h a, $i + 15, $w!(15));
        };
    }

    macro_rules! first {
        ($i:expr) => {
            w[$i]
        };
    }
    macro_rules! next {
        ($i:expr) => {{
            let x = w[($i + 14) & 15];
            let y = w[($i + 1) & 15];
            let (x, y) = if BMI {
                (
                    x.rotate_right(17) ^ x.rotate_right(19) ^ (x >> 10),
                    y.rotate_right(7) ^ y.rotate_right(18) ^ (y >> 3),
                )
            } else {
                (
                    (x ^ x.rotate_right(2)).rotate_right(17) ^ (x >> 10),
                    (y ^ y.rotate_right(11)).rotate_right(7) ^ (y >> 3),
                )
            };
            w[$i] = w[$i].wrapping_add(x.wrapping_add(w[($i + 9) & 15]).wrapping_add(y));
            w[$i]
        }};
    }

    rounds16!(0, first);
    let mut i = 16;
    while i < 64 {
        rounds16!(i, next);
        i += 16;
    }

    for (s, v) in state.iter_mut().zip([a, b, c, d, e, f, g, h]) {
        *s = s.wrapping_add(v);
    }
}

/// The SHA extensions of x86.
#[cfg(any(target_arch = "x86", target_arch = "x86_64"))]
mod x86_sha {
    use super::SHA256_K;
    #[cfg(target_arch = "x86")]
    use core::arch::x86::*;
    #[cfg(target_arch = "x86_64")]
    use core::arch::x86_64::*;

    /// # Safety
    /// The CPU must have the features, and `data` must be readable for
    /// `blocks * 64` bytes.
    #[target_feature(enable = "sha", enable = "ssse3", enable = "sse4.1")]
    pub(super) unsafe fn transform(state: &mut [u32; 8], mut data: *const u8, blocks: usize) {
        let swap = _mm_set_epi64x(0x0c0d0e0f_08090a0b, 0x04050607_00010203);
        let k = SHA256_K.0.as_ptr().cast::<__m128i>();
        let low = state.as_mut_ptr().cast::<__m128i>();
        let high = low.add(1);

        // The instructions take the state as ABEF and CDGH.
        let badc = _mm_shuffle_epi32::<0xb1>(_mm_loadu_si128(low));
        let hgfe = _mm_shuffle_epi32::<0x1b>(_mm_loadu_si128(high));
        let mut abef = _mm_alignr_epi8::<8>(badc, hgfe);
        let mut cdgh = _mm_blend_epi16::<0xf0>(hgfe, badc);

        for _ in 0..blocks {
            let abef_start = abef;
            let cdgh_start = cdgh;

            let mut w = [_mm_setzero_si128(); 4];
            for i in 0..16 {
                let [w0, w1, w2, w3] = w;
                let next = if i < 4 {
                    _mm_shuffle_epi8(_mm_loadu_si128(data.cast::<__m128i>().add(i)), swap)
                } else {
                    let t =
                        _mm_add_epi32(_mm_sha256msg1_epu32(w0, w1), _mm_alignr_epi8::<4>(w3, w2));
                    _mm_sha256msg2_epu32(t, w3)
                };
                w = [w1, w2, w3, next];

                // Four rounds.
                let t = _mm_add_epi32(next, _mm_load_si128(k.add(i)));
                cdgh = _mm_sha256rnds2_epu32(cdgh, abef, t);
                abef = _mm_sha256rnds2_epu32(abef, cdgh, _mm_shuffle_epi32::<0x0e>(t));
            }

            abef = _mm_add_epi32(abef, abef_start);
            cdgh = _mm_add_epi32(cdgh, cdgh_start);
            data = data.add(64);
        }

        let feba = _mm_shuffle_epi32::<0x1b>(abef);
        let dchg = _mm_shuffle_epi32::<0xb1>(cdgh);
        _mm_storeu_si128(low, _mm_blend_epi16::<0xf0>(feba, dchg));
        _mm_storeu_si128(high, _mm_alignr_epi8::<8>(dchg, feba));
    }
}

/// The SHA-2 instructions of 64-bit ARM.
#[cfg(all(target_arch = "aarch64", target_endian = "little"))]
mod arm64_sha2 {
    use super::SHA256_K;
    use core::arch::aarch64::*;

    /// # Safety
    /// The CPU must have the feature, and `data` must be readable for
    /// `blocks * 64` bytes.
    #[target_feature(enable = "neon", enable = "sha2")]
    pub(super) unsafe fn transform(state: &mut [u32; 8], mut data: *const u8, blocks: usize) {
        let k = SHA256_K.0.as_ptr();
        let state = state.as_mut_ptr();
        let mut abcd = vld1q_u32(state);
        let mut efgh = vld1q_u32(state.add(4));

        for _ in 0..blocks {
            let abcd_start = abcd;
            let efgh_start = efgh;

            let mut w = [vdupq_n_u32(0); 4];
            for i in 0..16 {
                let [w0, w1, w2, w3] = w;
                let next = if i < 4 {
                    vreinterpretq_u32_u8(vrev32q_u8(vld1q_u8(data.add(i * 16))))
                } else {
                    vsha256su1q_u32(vsha256su0q_u32(w0, w1), w2, w3)
                };
                w = [w1, w2, w3, next];

                // Four rounds.
                let t = vaddq_u32(next, vld1q_u32(k.add(i * 4)));
                let abcd_old = abcd;
                abcd = vsha256hq_u32(abcd, efgh, t);
                efgh = vsha256h2q_u32(efgh, abcd_old, t);
            }

            abcd = vaddq_u32(abcd, abcd_start);
            efgh = vaddq_u32(efgh, efgh_start);
            data = data.add(64);
        }

        vst1q_u32(state, abcd);
        vst1q_u32(state.add(4), efgh);
    }
}

unsafe fn process(check: *mut lzma_check_state) {
    transform(
        &mut (*check).state.sha256.state,
        ::core::ptr::addr_of!((*check).buffer.u8_0) as *const u8,
        1,
    );
}
pub unsafe fn lzma_sha256_init(check: *mut lzma_check_state) {
    let s: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    core::ptr::copy_nonoverlapping(
        ::core::ptr::addr_of!(s) as *const u8,
        ::core::ptr::addr_of_mut!((*check).state.sha256.state) as *mut u8,
        core::mem::size_of::<[u32; 8]>(),
    );
    (*check).state.sha256.size = 0;
}
#[inline(never)]
pub unsafe fn lzma_sha256_update(
    mut buf: *const u8,
    mut size: size_t,
    check: *mut lzma_check_state,
) {
    let buffered: size_t = ((*check).state.sha256.size & 0x3f) as size_t;
    (*check).state.sha256.size = (*check).state.sha256.size.wrapping_add(size as u64);
    let buffer = ::core::ptr::addr_of_mut!((*check).buffer.u8_0) as *mut u8;

    if buffered > 0 {
        let copy_size = size.min(64 - buffered);
        core::ptr::copy_nonoverlapping(buf, buffer.add(buffered), copy_size);
        if buffered + copy_size < 64 {
            return;
        }
        process(check);
        buf = buf.add(copy_size);
        size -= copy_size;
    }

    // Whole blocks don't need to go through the buffer.
    let blocks = size / 64;
    if blocks > 0 {
        transform(&mut (*check).state.sha256.state, buf, blocks);
        buf = buf.add(blocks * 64);
        size %= 64;
    }

    if size > 0 {
        core::ptr::copy_nonoverlapping(buf, buffer, size);
    }
}
pub unsafe fn lzma_sha256_finish(check: *mut lzma_check_state) {
    let mut pos = ((*check).state.sha256.size & 0x3f) as usize;
    (*check).buffer.u8_0[pos] = 0x80;
    pos += 1;
    if pos > 64 - 8 {
        (&mut (*check).buffer.u8_0)[pos..].fill(0);
        process(check);
        pos = 0;
    }
    (&mut (*check).buffer.u8_0)[pos..64 - 8].fill(0);
    (*check).state.sha256.size = (*check).state.sha256.size.wrapping_mul(8);
    let size_bytes = (*check).state.sha256.size.to_be_bytes();
    core::ptr::copy_nonoverlapping(
        size_bytes.as_ptr(),
        (::core::ptr::addr_of_mut!((*check).buffer.u8_0) as *mut u8).add(64 - 8),
        size_bytes.len(),
    );
    process(check);
    let mut i: size_t = 0;
    while i < 8 {
        let bytes = (*check).state.sha256.state[i as usize].to_be_bytes();
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            (::core::ptr::addr_of_mut!((*check).buffer.u8_0) as *mut u8).add(i as usize * 4),
            bytes.len(),
        );
        i += 1;
    }
}
