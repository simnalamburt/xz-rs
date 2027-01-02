//! CRC32 and CRC64 implementations using x86 CLMUL instructions
//! (crc_x86_clmul.h, transpiled via c2rust and cleaned up).

use crate::types::size_t;

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

#[inline]
pub fn is_arch_extension_supported() -> bool {
    std::arch::is_x86_feature_detected!("ssse3")
        && std::arch::is_x86_feature_detected!("sse4.1")
        && std::arch::is_x86_feature_detected!("pclmulqdq")
}

#[inline(always)]
unsafe fn read16le(buf: *const u8) -> u16 {
    u16::from_le(core::ptr::read_unaligned(buf as *const u16))
}

#[inline(always)]
unsafe fn read32le(buf: *const u8) -> u32 {
    u32::from_le(core::ptr::read_unaligned(buf as *const u32))
}

#[inline(always)]
unsafe fn read64le(buf: *const u8) -> u64 {
    u64::from_le(core::ptr::read_unaligned(buf as *const u64))
}

#[cfg(target_arch = "x86")]
#[inline(always)]
unsafe fn my_set_low64(a: i64) -> __m128i {
    _mm_set_epi64x(0, a)
}

#[cfg(target_arch = "x86_64")]
#[inline(always)]
unsafe fn my_set_low64(a: i64) -> __m128i {
    _mm_cvtsi64_si128(a)
}

// Aligned so that the whole array is within the same cache line:
// more than one unaligned load can be done from this during one call.
// The bytes [0..32] are used with AND to clear the low bytes; the bytes
// [16..48] are for left shifts and [32..64] for right shifts.
#[repr(align(64))]
struct VMasks([u8; 64]);
static vmasks: VMasks = VMasks([
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
    0x00, 0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08, 0x09, 0x0A, 0x0B, 0x0C, 0x0D, 0x0E, 0x0F,
    0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF,
]);

// *Unaligned* 128-bit load
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn my_load128(p: *const u8) -> __m128i {
    _mm_loadu_si128(p as *const __m128i)
}

// Keep the highest "count" bytes as is and clear the remaining low bytes.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn keep_high_bytes(v: __m128i, count: size_t) -> __m128i {
    // my_load128 reads 16 bytes, so the offset must leave that much room
    // in the 64-byte table.
    debug_assert!(count <= 48);
    _mm_and_si128(my_load128(vmasks.0.as_ptr().add(count)), v)
}

// Shift the 128-bit value left by "amount" bytes (not bits).
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn shift_left(v: __m128i, amount: size_t) -> __m128i {
    // 32 - amount is an unsigned subtraction, so an amount above 32 would
    // wrap into a huge offset rather than a small one.
    debug_assert!(amount <= 16);
    _mm_shuffle_epi8(v, my_load128(vmasks.0.as_ptr().add(32 - amount)))
}

// Shift the 128-bit value right by "amount" bytes (not bits).
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn shift_right(v: __m128i, amount: size_t) -> __m128i {
    debug_assert!(amount <= 16);
    _mm_shuffle_epi8(v, my_load128(vmasks.0.as_ptr().add(32 + amount)))
}

#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn fold(v: __m128i, k: __m128i) -> __m128i {
    let a = _mm_clmulepi64_si128::<0x00>(v, k);
    let b = _mm_clmulepi64_si128::<0x11>(v, k);
    _mm_xor_si128(a, b)
}

#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn fold_xor(v: __m128i, k: __m128i, buf: *const u8) -> __m128i {
    _mm_xor_si128(my_load128(buf), fold(v, k))
}

// Load the last 1-7 input bytes into the high half of v0 for the
// 8..15-byte case; the i386 form mirrors the C #if branches.
#[cfg(target_arch = "x86")]
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn insert_high64(v0: __m128i, high: u64) -> __m128i {
    let v0 = _mm_insert_epi32::<2>(v0, high as i32);
    _mm_insert_epi32::<3>(v0, (high >> 32) as i32)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn insert_high64(v0: __m128i, high: u64) -> __m128i {
    _mm_insert_epi64::<1>(v0, high as i64)
}

#[cfg(target_arch = "x86")]
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn extract_crc64(v0: __m128i) -> u64 {
    ((_mm_extract_epi32::<3>(v0) as u32 as u64) << 32) | _mm_extract_epi32::<2>(v0) as u32 as u64
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn extract_crc64(v0: __m128i) -> u64 {
    _mm_extract_epi64::<1>(v0) as u64
}

/// Two 64-bit halves of one vector, the low one first.
#[repr(align(16))]
struct Const([u64; 2]);

/// `foldN` moves a vector N bits towards the end of the input. The values for
/// 512 and 128 bits and `mu_p` are printed by crc_clmul_consts_gen.c; the
/// others come from the same formula with 8, 3 and 2 in place of its 4.
struct Consts {
    fold1024: Const,
    fold512: Const,
    fold384: Const,
    fold256: Const,
    fold128: Const,
    mu_p: Const,
    /// All bits of the CRC set, in the half where the result is.
    invert: Const,
}

static CRC32_CONSTS: Consts = Consts {
    fold1024: Const([0x0000_0000_33ff_f533, 0x0000_0000_910e_eec1]),
    fold512: Const([0x0000_0000_8f35_2d95, 0x0000_0000_1d95_13d7]),
    fold384: Const([0x0000_0000_3db1_ecdc, 0x0000_0000_af44_9247]),
    fold256: Const([0x0000_0000_f1da_05aa, 0x0000_0000_8125_6527]),
    fold128: Const([0x0000_0000_ae68_9191, 0x0000_0000_ccaa_009e]),
    mu_p: Const([0x0000_0001_db71_0640, 0xb4e5_b025_f701_1641]),
    invert: Const([0, 0xffff_ffff]),
};

static CRC64_CONSTS: Consts = Consts {
    fold1024: Const([0x8757_d71d_4fcc_1000, 0xd7d8_6b2a_f73d_e740]),
    fold512: Const([0x6ae3_efbb_9dd4_41f3, 0x081f_6054_a784_2df4]),
    fold384: Const([0xb5ea_1af9_c013_aca4, 0x69a3_5d91_c373_0254]),
    fold256: Const([0x6009_5b00_8a9e_fa44, 0x3be6_53a3_0fe1_af51]),
    fold128: Const([0xe05d_d497_ca39_3ae4, 0xdabe_95af_c787_5f40]),
    mu_p: Const([0x92d8_af2b_af0e_1e84, 0x9c3e_466c_1729_63d5]),
    invert: Const([0, 0xffff_ffff_ffff_ffff]),
};

/// Load a constant for `_mm_clmulepi64_si128`.
///
/// The load is volatile so that the compiler can't see the value. When it
/// can, LLVM builds the half that one instruction uses with `mov` and `movq`,
/// and `movq` waits for the same execution port as the multiplications.
#[target_feature(enable = "sse2")]
#[inline]
unsafe fn load_const(value: &'static Const) -> __m128i {
    core::ptr::read_volatile((value as *const Const).cast::<__m128i>())
}

/// Invert the bits of the result.
///
/// This is an XOR that the compiler can't move. It would move it behind the
/// last multiplication, and then the result has to wait for both.
///
/// `AVX` is for a caller with the feature. The upper halves of its registers
/// can be in use, and each switch to an instruction in the older encoding
/// takes hundreds of cycles then.
#[target_feature(enable = "sse2")]
#[inline]
unsafe fn invert_result<const AVX: bool>(mut v: __m128i, invert: &'static Const) -> __m128i {
    if AVX {
        core::arch::asm!(
            "vpxor {v}, {v}, xmmword ptr [{invert}]",
            v = inout(xmm_reg) v,
            invert = in(reg) invert,
            options(pure, readonly, nostack, preserves_flags),
        );
    } else {
        core::arch::asm!(
            "pxor {v}, xmmword ptr [{invert}]",
            v = inout(xmm_reg) v,
            invert = in(reg) invert,
            options(pure, readonly, nostack, preserves_flags),
        );
    }
    v
}

/// Start a cache line of code here.
///
/// A CRC of a short input takes only a few nanoseconds. How the code is spread over
/// cache lines changes that by up to 40%, and without this it depends on the size of
/// unrelated functions, because functions start at any multiple of 16 bytes.
#[inline(always)]
fn align_code() {
    // SAFETY: this only adds instructions that do nothing.
    unsafe { core::arch::asm!(".p2align 6", options(nomem, nostack, preserves_flags)) }
}

/// The shortest input that goes to [`fold_wide`]. It is faster from about 520 bytes on,
/// but not if the bytes were written just before, as by a decoder: a load of 32 bytes
/// waits longer for the stores.
const WIDE_MIN: size_t = 768;

pub(crate) fn is_wide_supported() -> bool {
    std::arch::is_x86_feature_detected!("vpclmulqdq") && std::arch::is_x86_feature_detected!("avx2")
}

/// Fold an input of at least 256 bytes with 256-bit vectors, which does twice
/// as much per instruction. The result is what [`fold_long`] returns.
///
/// # Safety
/// `is_arch_extension_supported()` and `is_wide_supported()` must have
/// returned true, and `buf` must be readable for `size` bytes, at least 256.
#[target_feature(enable = "avx2", enable = "pclmulqdq")]
#[inline]
unsafe fn fold_wide(
    crc: __m128i,
    mut buf: *const u8,
    mut size: size_t,
    consts: &'static Consts,
) -> __m128i {
    // The intrinsic for this instruction is newer than the oldest compiler
    // that this crate supports.
    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn fold(v: __m256i, k: __m256i) -> __m256i {
        let low: __m256i;
        let high: __m256i;
        core::arch::asm!(
            "vpclmulqdq {low}, {v}, {k}, 0x00",
            "vpclmulqdq {high}, {v}, {k}, 0x11",
            v = in(ymm_reg) v,
            k = in(ymm_reg) k,
            low = out(ymm_reg) low,
            high = lateout(ymm_reg) high,
            options(pure, nomem, nostack, preserves_flags),
        );
        _mm256_xor_si256(low, high)
    }

    #[target_feature(enable = "avx2")]
    #[inline]
    unsafe fn load(p: *const u8) -> __m256i {
        _mm256_loadu_si256(p.cast())
    }

    debug_assert!(size >= 256);
    let k = _mm256_broadcastsi128_si256(load_const(&consts.fold1024));
    let mut a = _mm256_xor_si256(load(buf), _mm256_zextsi128_si256(crc));
    let mut b = load(buf.add(32));
    let mut c = load(buf.add(64));
    let mut d = load(buf.add(96));
    buf = buf.add(128);
    size -= 128;
    while size >= 128 {
        a = _mm256_xor_si256(fold(a, k), load(buf));
        b = _mm256_xor_si256(fold(b, k), load(buf.add(32)));
        c = _mm256_xor_si256(fold(c, k), load(buf.add(64)));
        d = _mm256_xor_si256(fold(d, k), load(buf.add(96)));
        buf = buf.add(128);
        size -= 128;
    }

    let k = _mm256_broadcastsi128_si256(load_const(&consts.fold512));
    let a = _mm256_xor_si256(fold(a, k), c);
    let b = _mm256_xor_si256(fold(b, k), d);
    fold_long(
        _mm256_castsi256_si128(a),
        _mm256_extracti128_si256::<1>(a),
        _mm256_castsi256_si128(b),
        _mm256_extracti128_si256::<1>(b),
        buf,
        size,
        consts,
    )
}

/// Fold the rest of an input whose first 64 bytes, already combined with the
/// CRC, are in `v0` to `v3`. The result is ready for the Barrett reduction.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn fold_long(
    mut v0: __m128i,
    mut v1: __m128i,
    mut v2: __m128i,
    mut v3: __m128i,
    mut buf: *const u8,
    mut size: size_t,
    consts: &'static Consts,
) -> __m128i {
    let fold512 = load_const(&consts.fold512);
    while size >= 64 {
        v0 = fold_xor(v0, fold512, buf);
        v1 = fold_xor(v1, fold512, buf.add(16));
        v2 = fold_xor(v2, fold512, buf.add(32));
        v3 = fold_xor(v3, fold512, buf.add(48));
        buf = buf.add(64);
        size -= 64;
    }

    // Each lane moves straight to the last position instead of through its
    // neighbor as in the C code. The three folds don't depend on each other
    // this way.
    v0 = fold(v0, load_const(&consts.fold384));
    v0 = _mm_xor_si128(v0, fold(v1, load_const(&consts.fold256)));
    v0 = _mm_xor_si128(v0, fold(v2, load_const(&consts.fold128)));
    v0 = _mm_xor_si128(v0, v3);
    fold_short(v0, buf, size, consts)
}

/// As [`fold_long`], with the first 16 bytes in `v0`.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn fold_short(
    mut v0: __m128i,
    mut buf: *const u8,
    mut size: size_t,
    consts: &'static Consts,
) -> __m128i {
    let fold128 = load_const(&consts.fold128);
    while size >= 16 {
        v0 = fold_xor(v0, fold128, buf);
        buf = buf.add(16);
        size -= 16;
    }

    if size > 0 {
        // The last "size" input bytes go to the high bytes of v1:
        // a full 16-byte load whose low bytes are then cleared.
        let mut v1 = my_load128(buf.add(size).sub(16));
        v1 = keep_high_bytes(v1, size);

        // Shift high bytes from v0 to the low bytes of v1, then
        // shift the high bytes of v0 away padding with zeros.
        v1 = _mm_or_si128(v1, shift_right(v0, size));
        v0 = shift_left(v0, 16 - size);

        v0 = _mm_xor_si128(v1, fold(v0, fold128));
    }

    let v1 = _mm_srli_si128::<8>(v0);
    v0 = _mm_clmulepi64_si128::<0x10>(v0, fold128);
    _mm_xor_si128(v0, v1)
}

/// # Safety
///
/// `is_arch_extension_supported()` must have returned true, and `buf`
/// must point to at least `size` readable bytes.
///
/// The unguarded contract comes from crc_x86_clmul.h, where the same
/// function is reachable only through the C feature dispatch and performs
/// no check of its own. Calling it on a CPU without those extensions
/// executes an illegal instruction rather than merely being unsound.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
pub unsafe fn crc32_arch_optimized(buf: *const u8, size: size_t, crc: u32) -> u32 {
    crc32_clmul::<false>(buf, size, crc)
}

/// The body of [`crc32_arch_optimized`], in the form that the function
/// pointer in crc32_fast.rs takes. `WIDE` needs [`is_wide_supported`] too.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
pub(crate) unsafe extern "C" fn crc32_clmul<const WIDE: bool>(
    mut buf: *const u8,
    mut size: size_t,
    mut crc: u32,
) -> u32 {
    align_code();
    if size == 0 {
        return crc;
    }

    crc = !crc;

    let v0: __m128i;
    if size < 8 {
        let mut x: u64 = crc as u64;
        let mut i: u32 = 0;

        if size & 4 != 0 {
            x ^= read32le(buf) as u64;
            buf = buf.add(4);
            i = 32;
        }

        if size & 2 != 0 {
            x ^= (read16le(buf) as u64) << i;
            buf = buf.add(2);
            i += 16;
        }

        if size & 1 != 0 {
            x ^= (*buf as u64) << i;
        }

        v0 = shift_left(my_set_low64(x as i64), 8 - size);
    } else if size < 16 {
        let first = my_set_low64((crc as u64 ^ read64le(buf)) as i64);

        // buf is intentionally left 8 bytes behind so that the last
        // 1-7 bytes can be read with read64le(buf + size).
        size -= 8;

        v0 = if size > 0 {
            let padding = 8 - size;
            let high = read64le(buf.add(size)) >> (padding * 8);
            let v = shift_left(insert_high64(first, high), padding);
            let fold128 = load_const(&CRC32_CONSTS.fold128);
            _mm_xor_si128(
                _mm_clmulepi64_si128::<0x10>(v, fold128),
                _mm_srli_si128::<8>(v),
            )
        } else {
            first
        };
    } else {
        let first = my_set_low64(crc as u64 as i64);
        if size < 64 {
            // Read the first (and possibly the only) full 16 bytes.
            let first = _mm_xor_si128(first, my_load128(buf));
            v0 = fold_short(first, buf.add(16), size - 16, &CRC32_CONSTS);
        } else if !WIDE || size < WIDE_MIN {
            v0 = fold_long(
                _mm_xor_si128(first, my_load128(buf)),
                my_load128(buf.add(16)),
                my_load128(buf.add(32)),
                my_load128(buf.add(48)),
                buf.add(64),
                size - 64,
                &CRC32_CONSTS,
            );
        } else {
            return crc32_wide(buf, size, crc);
        }
    }

    crc32_reduce::<false>(v0)
}

/// # Safety
/// See [`fold_wide`]. `crc` must have been inverted already.
#[target_feature(enable = "avx2", enable = "pclmulqdq")]
unsafe extern "C" fn crc32_wide(buf: *const u8, size: size_t, crc: u32) -> u32 {
    let crc = my_set_low64(crc as u64 as i64);
    crc32_reduce::<true>(fold_wide(crc, buf, size, &CRC32_CONSTS))
}

#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn crc32_reduce<const AVX: bool>(mut v0: __m128i) -> u32 {
    let mu_p = load_const(&CRC32_CONSTS.mu_p);

    // Barrett reduction
    let mut v1 = _mm_clmulepi64_si128::<0x10>(v0, mu_p); // v0 * mu
    v1 = _mm_clmulepi64_si128::<0x00>(v1, mu_p); // v1 * p
    v0 = _mm_xor_si128(invert_result::<AVX>(v0, &CRC32_CONSTS.invert), v1);
    _mm_extract_epi32::<2>(v0) as u32
}

/// # Safety
///
/// `is_arch_extension_supported()` must have returned true, and `buf`
/// must point to at least `size` readable bytes.
///
/// The unguarded contract comes from crc_x86_clmul.h, where the same
/// function is reachable only through the C feature dispatch and performs
/// no check of its own. Calling it on a CPU without those extensions
/// executes an illegal instruction rather than merely being unsound.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
pub unsafe fn crc64_arch_optimized(buf: *const u8, size: size_t, crc: u64) -> u64 {
    crc64_clmul::<false>(buf, size, crc)
}

/// The body of [`crc64_arch_optimized`], in the form that the function
/// pointer in crc64_fast.rs takes. `WIDE` needs [`is_wide_supported`] too.
#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
pub(crate) unsafe extern "C" fn crc64_clmul<const WIDE: bool>(
    mut buf: *const u8,
    mut size: size_t,
    mut crc: u64,
) -> u64 {
    align_code();
    if size == 0 {
        return crc;
    }

    crc = !crc;

    let v0: __m128i;
    if size < 8 {
        let mut x: u64 = crc;
        let mut i: u32 = 0;

        if size & 4 != 0 {
            x ^= read32le(buf) as u64;
            buf = buf.add(4);
            i = 32;
        }

        if size & 2 != 0 {
            x ^= (read16le(buf) as u64) << i;
            buf = buf.add(2);
            i += 16;
        }

        if size & 1 != 0 {
            x ^= (*buf as u64) << i;
        }

        v0 = shift_left(my_set_low64(x as i64), 8 - size);
    } else if size < 16 {
        let first = my_set_low64((crc ^ read64le(buf)) as i64);

        // buf is intentionally left 8 bytes behind so that the last
        // 1-7 bytes can be read with read64le(buf + size).
        size -= 8;

        v0 = if size > 0 {
            let padding = 8 - size;
            let high = read64le(buf.add(size)) >> (padding * 8);
            let v = shift_left(insert_high64(first, high), padding);
            let fold128 = load_const(&CRC64_CONSTS.fold128);
            _mm_xor_si128(
                _mm_clmulepi64_si128::<0x10>(v, fold128),
                _mm_srli_si128::<8>(v),
            )
        } else {
            first
        };
    } else {
        let first = my_set_low64(crc as i64);
        if size < 64 {
            // Read the first (and possibly the only) full 16 bytes.
            let first = _mm_xor_si128(first, my_load128(buf));
            v0 = fold_short(first, buf.add(16), size - 16, &CRC64_CONSTS);
        } else if !WIDE || size < WIDE_MIN {
            v0 = fold_long(
                _mm_xor_si128(first, my_load128(buf)),
                my_load128(buf.add(16)),
                my_load128(buf.add(32)),
                my_load128(buf.add(48)),
                buf.add(64),
                size - 64,
                &CRC64_CONSTS,
            );
        } else {
            return crc64_wide(buf, size, crc);
        }
    }

    crc64_reduce::<false>(v0)
}

/// # Safety
/// See [`fold_wide`]. `crc` must have been inverted already.
#[target_feature(enable = "avx2", enable = "pclmulqdq")]
unsafe extern "C" fn crc64_wide(buf: *const u8, size: size_t, crc: u64) -> u64 {
    let crc = my_set_low64(crc as i64);
    crc64_reduce::<true>(fold_wide(crc, buf, size, &CRC64_CONSTS))
}

#[target_feature(enable = "ssse3", enable = "sse4.1", enable = "pclmulqdq")]
#[inline]
unsafe fn crc64_reduce<const AVX: bool>(mut v0: __m128i) -> u64 {
    let mu_p = load_const(&CRC64_CONSTS.mu_p);

    // Barrett reduction. Because p is 65 bits but one bit doesn't fit
    // into the 64-bit half of __m128i, finish the second clmul by
    // shifting v1 left by 64 bits and xorring it to the final result.
    let mut v1 = _mm_clmulepi64_si128::<0x10>(v0, mu_p); // v0 * mu
    let v2 = _mm_slli_si128::<8>(v1);
    v1 = _mm_clmulepi64_si128::<0x00>(v1, mu_p); // v1 * p
    v0 = _mm_xor_si128(invert_result::<AVX>(v0, &CRC64_CONSTS.invert), v2);
    v0 = _mm_xor_si128(v0, v1);
    extract_crc64(v0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::check::crc32_fast::lzma_crc32_generic;
    use crate::check::crc64_fast::lzma_crc64_generic;

    fn pseudo_random(seed: u64, len: usize) -> Vec<u8> {
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
                (state >> 56) as u8
            })
            .collect()
    }

    // Lengths crossing every branch: <8 bit-tests, ==8, every 8..16
    // padding, every 16..32 tail size (each uses a distinct vmasks
    // window), the 48-byte preload, the 64-byte fold loop, and ragged
    // tails.
    const LENGTHS: &[usize] = &[
        0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24,
        25, 26, 27, 28, 29, 30, 31, 32, 47, 48, 63, 64, 65, 96, 127, 128, 129, 255, 256, 1000,
        4096,
    ];

    #[test]
    fn clmul_crc32_matches_generic() {
        if !is_arch_extension_supported() {
            eprintln!("skipping: CLMUL not supported on this CPU");
            return;
        }
        let data = pseudo_random(32, 8192);
        for &len in LENGTHS {
            for offset in 0..8 {
                let buf = &data[offset..offset + len];
                for init in [0u32, 0xFFFF_FFFF, 0x1234_5678] {
                    let expected = lzma_crc32_generic(buf, init);
                    let got = unsafe { crc32_arch_optimized(buf.as_ptr(), buf.len(), init) };
                    assert_eq!(got, expected, "len={len} offset={offset} init={init:#x}");
                }
            }
        }
        // Chained updates across an odd split.
        let mid = lzma_crc32_generic(&data[..1234], 0);
        let expected = lzma_crc32_generic(&data[1234..4000], mid);
        let got = unsafe { crc32_arch_optimized(data[1234..4000].as_ptr(), 4000 - 1234, mid) };
        assert_eq!(got, expected);
    }

    #[test]
    fn clmul_crc64_matches_generic() {
        if !is_arch_extension_supported() {
            eprintln!("skipping: CLMUL not supported on this CPU");
            return;
        }
        let data = pseudo_random(64, 8192);
        for &len in LENGTHS {
            for offset in 0..8 {
                let buf = &data[offset..offset + len];
                for init in [0u64, u64::MAX, 0x0123_4567_89AB_CDEF] {
                    let expected = unsafe { lzma_crc64_generic(buf.as_ptr(), buf.len(), init) };
                    let got = unsafe { crc64_arch_optimized(buf.as_ptr(), buf.len(), init) };
                    assert_eq!(got, expected, "len={len} offset={offset} init={init:#x}");
                }
            }
        }
        let mid = unsafe { lzma_crc64_generic(data.as_ptr(), 1234, 0) };
        let expected = unsafe { lzma_crc64_generic(data[1234..4000].as_ptr(), 4000 - 1234, mid) };
        let got = unsafe { crc64_arch_optimized(data[1234..4000].as_ptr(), 4000 - 1234, mid) };
        assert_eq!(got, expected);
    }
}
