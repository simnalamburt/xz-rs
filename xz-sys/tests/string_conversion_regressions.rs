#![cfg(not(target_family = "wasm"))]

use std::ffi::CStr;
use std::ptr;

use xz_sys::*;

type CInt = std::os::raw::c_int;

#[test]
fn str_to_filters_null_pointer_message_matches_c_api() {
    let mut filters = [lzma_filter {
        id: LZMA_VLI_UNKNOWN,
        options: ptr::null_mut(),
    }; 5];
    let mut error_pos: CInt = -1;

    unsafe {
        let msg = lzma_str_to_filters(
            ptr::null(),
            &mut error_pos,
            filters.as_mut_ptr(),
            0,
            ptr::null(),
        );

        assert_eq!(error_pos, 0);
        assert_eq!(
            CStr::from_ptr(msg).to_bytes(),
            b"Unexpected NULL pointer argument(s) to lzma_str_to_filters()"
        );
    }
}

const END: lzma_filter = lzma_filter {
    id: LZMA_VLI_UNKNOWN,
    options: ptr::null_mut(),
};

#[test]
fn str_to_filters_reports_the_position_and_leaves_the_array_alone() {
    let cases: [(&CStr, u32, CInt, &[u8]); 6] = [
        (
            c"",
            0,
            0,
            b"Empty string is not allowed, try '6' if a default value is needed",
        ),
        (c"6x", 0, 1, b"Unsupported flag in the preset"),
        (c"  foo", 0, 2, b"Unknown filter name"),
        (
            c"x86 lzma2:dict=1MiX",
            0,
            16,
            b"Invalid multiplier suffix (KiB, MiB, or GiB)",
        ),
        (
            c"x86",
            0,
            3,
            b"Invalid filter chain ('lzma2' missing at the end?)",
        ),
        (c"6", 0x4, 0, b"Unsupported flags to lzma_str_to_filters()"),
    ];
    for (string, flags, position, message) in cases {
        let mut filters = [END; 5];
        filters[0].id = 123;
        let mut error_pos: CInt = -1;
        unsafe {
            let msg = lzma_str_to_filters(
                string.as_ptr(),
                &mut error_pos,
                filters.as_mut_ptr(),
                flags,
                ptr::null(),
            );
            assert_eq!(CStr::from_ptr(msg).to_bytes(), message);
            assert_eq!((error_pos, filters[0].id), (position, 123));
            let again = lzma_str_to_filters(
                string.as_ptr(),
                ptr::null_mut(),
                filters.as_mut_ptr(),
                flags,
                ptr::null(),
            );
            assert_eq!(CStr::from_ptr(again).to_bytes(), message);
        }
    }
    let mut error_pos: CInt = -1;
    unsafe {
        let filters = ptr::null_mut();
        assert!(
            !lzma_str_to_filters(c"6".as_ptr(), &mut error_pos, filters, 0, ptr::null()).is_null()
        );
    }
    assert_eq!(error_pos, 0);
}

#[test]
fn str_functions_set_the_output_to_null_on_errors() {
    let garbage = ptr::dangling_mut();
    let mut filters = [END; 2];
    filters[0].id = 123;
    unsafe {
        for (chain, flags, ret) in [
            (ptr::null(), 0, LZMA_PROG_ERROR),
            (&END, 0, LZMA_OPTIONS_ERROR),
            (filters.as_ptr(), 0, LZMA_OPTIONS_ERROR),
            (filters.as_ptr(), 0x1000, LZMA_OPTIONS_ERROR),
        ] {
            let mut string = garbage;
            assert_eq!(
                lzma_str_from_filters(&mut string, chain, flags, ptr::null()),
                ret
            );
            assert!(string.is_null());
            assert_eq!(
                lzma_str_from_filters(ptr::null_mut(), chain, flags, ptr::null()),
                LZMA_PROG_ERROR
            );
        }
        for (id, flags) in [(123, 0), (LZMA_VLI_UNKNOWN, 0x1000)] {
            let mut string = garbage;
            assert_eq!(
                lzma_str_list_filters(&mut string, id, flags, ptr::null()),
                LZMA_OPTIONS_ERROR
            );
            assert!(string.is_null());
            assert_eq!(
                lzma_str_list_filters(ptr::null_mut(), id, flags, ptr::null()),
                LZMA_PROG_ERROR
            );
        }
    }
}

#[test]
fn a_chain_survives_the_round_trip() {
    // The array needs no initialisation.
    let mut filters = [const { std::mem::MaybeUninit::<lzma_filter>::uninit() }; 5];
    let filters = filters.as_mut_ptr().cast();
    let text = c"x86 delta:dist=4 lzma2:dict=1MiB,lc=2,lp=1,pb=3,mode=fast,nice=100,mf=hc4,depth=7";
    unsafe {
        assert!(
            lzma_str_to_filters(text.as_ptr(), ptr::null_mut(), filters, 0, ptr::null()).is_null()
        );
        let mut string = ptr::null_mut();
        assert_eq!(
            lzma_str_from_filters(&mut string, filters, 0x10, ptr::null()),
            LZMA_OK
        );
        assert_eq!(CStr::from_ptr(string), text);
        lzma_free(string.cast(), ptr::null());
        lzma_filters_free(filters, ptr::null());
    }
}
