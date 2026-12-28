use crate::check::crc64_fast::lzma_crc64;
use crate::check::sha256::{lzma_sha256_finish, lzma_sha256_init, lzma_sha256_update};
use crate::types::*;
pub fn lzma_check_is_supported(check_type: lzma_check) -> lzma_bool {
    if check_type as c_uint > LZMA_CHECK_ID_MAX as c_uint {
        return false as lzma_bool;
    }
    static available_checks: [lzma_bool; 16] = [
        true as lzma_bool,
        true as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        true as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        true as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
        false as lzma_bool,
    ];
    available_checks[check_type as usize]
}
pub fn lzma_check_size(check_type: lzma_check) -> u32 {
    if check_type as c_uint > LZMA_CHECK_ID_MAX as c_uint {
        return UINT32_MAX;
    }
    static check_sizes: [u8; 16] = [
        0, 4 as u8, 4 as u8, 4 as u8, 8 as u8, 8 as u8, 8 as u8, 16 as u8, 16 as u8, 16 as u8,
        32 as u8, 32 as u8, 32 as u8, 64 as u8, 64 as u8, 64 as u8,
    ];
    check_sizes[check_type as usize] as u32
}
pub unsafe fn lzma_check_init(check: *mut lzma_check_state, check_type: lzma_check) {
    if check.is_null() {
        return;
    }

    match check_type {
        LZMA_CHECK_CRC32 => {
            (*check).state.crc32 = 0;
        }
        LZMA_CHECK_CRC64 => {
            (*check).state.crc64 = 0;
        }
        LZMA_CHECK_SHA256 => {
            lzma_sha256_init(check);
        }
        LZMA_CHECK_NONE | _ => {}
    };
}
#[inline]
pub unsafe fn lzma_check_update(
    check: *mut lzma_check_state,
    check_type: lzma_check,
    buf: *const u8,
    size: size_t,
) {
    if check.is_null() {
        return;
    }

    match check_type {
        LZMA_CHECK_CRC32 => {
            (*check).state.crc32 = lzma_crc32(buf, size, (*check).state.crc32);
        }
        LZMA_CHECK_CRC64 => {
            (*check).state.crc64 = lzma_crc64(buf, size, (*check).state.crc64);
        }
        LZMA_CHECK_SHA256 => {
            lzma_sha256_update(buf, size, check);
        }
        _ => {}
    };
}
pub unsafe fn lzma_check_finish(check: *mut lzma_check_state, check_type: lzma_check) {
    if check.is_null() {
        return;
    }

    match check_type {
        LZMA_CHECK_CRC32 => {
            let bytes = (*check).state.crc32.to_le_bytes();
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                ::core::ptr::addr_of_mut!((*check).buffer.u8_0) as *mut u8,
                bytes.len(),
            );
        }
        LZMA_CHECK_CRC64 => {
            let bytes = (*check).state.crc64.to_le_bytes();
            core::ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                ::core::ptr::addr_of_mut!((*check).buffer.u8_0) as *mut u8,
                bytes.len(),
            );
        }
        LZMA_CHECK_SHA256 => {
            lzma_sha256_finish(check);
        }
        _ => {}
    };
}
