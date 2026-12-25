//! What is left behind and returned when a call fails.
#![cfg(not(target_family = "wasm"))]

mod common;

use std::mem;
use std::ptr;

use common::Limited;
use xz_sys::*;

const DATA: &[u8] = b"Hello World!\n";
const BAD_PRESET: u32 = 7777;

unsafe fn live_stream() -> lzma_stream {
    let mut out = [0u8; 256];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(lzma_easy_encoder(&mut strm, 0, LZMA_CHECK_CRC32), LZMA_OK);
        strm.next_in = DATA.as_ptr();
        strm.avail_in = DATA.len();
        strm.next_out = out.as_mut_ptr();
        strm.avail_out = out.len();
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        assert!(strm.total_in > 0 && strm.total_out > 0);
        strm
    }
}

#[test]
fn memusage_of_an_invalid_preset_is_uint64_max() {
    unsafe {
        assert_eq!(lzma_easy_encoder_memusage(BAD_PRESET), u64::MAX);
        assert_eq!(lzma_easy_decoder_memusage(BAD_PRESET), u64::MAX);
        let preset = 6 | LZMA_PRESET_EXTREME;
        assert!((80 << 20..110 << 20).contains(&lzma_easy_encoder_memusage(preset)));
        assert!((8 << 20..10 << 20).contains(&lzma_easy_decoder_memusage(preset)));
    }
}

#[test]
fn stream_buffer_decode_tells_truncated_input_from_a_small_buffer() {
    unsafe {
        let mut file = [0u8; 256];
        let mut size = 0;
        let ret = lzma_easy_buffer_encode(
            0,
            LZMA_CHECK_CRC32,
            ptr::null(),
            DATA.as_ptr(),
            DATA.len(),
            file.as_mut_ptr(),
            &mut size,
            file.len(),
        );
        assert_eq!(ret, LZMA_OK);
        for (in_size, out_size, expected) in [
            (size, DATA.len(), LZMA_OK),
            (size - 1, DATA.len(), LZMA_DATA_ERROR),
            (size / 2, DATA.len(), LZMA_DATA_ERROR),
            (0, DATA.len(), LZMA_DATA_ERROR),
            (size, DATA.len() - 1, LZMA_BUF_ERROR),
        ] {
            let mut out = [0u8; DATA.len()];
            let (mut memlimit, mut in_pos, mut out_pos) = (u64::MAX, 0, 0);
            let ret = lzma_stream_buffer_decode(
                &mut memlimit,
                0,
                ptr::null(),
                file.as_ptr(),
                &mut in_pos,
                in_size,
                out.as_mut_ptr(),
                &mut out_pos,
                out_size,
            );
            assert_eq!(ret, expected, "{in_size} {out_size}");
            let positions = if ret == LZMA_OK {
                (size, out_size)
            } else {
                (0, 0)
            };
            assert_eq!((in_pos, out_pos), positions);
        }
    }
}

#[test]
fn easy_encoder_with_an_invalid_preset_ends_the_stream() {
    unsafe {
        let mut strm = live_stream();
        let ret = lzma_easy_encoder(&mut strm, BAD_PRESET, LZMA_CHECK_CRC32);
        assert_eq!(ret, LZMA_OPTIONS_ERROR);
        assert!(strm.internal.is_null());
        assert_eq!((strm.total_in, strm.total_out), (0, 0));
        lzma_end(&mut strm);
    }
}

#[test]
fn totals_are_reset_when_nothing_can_be_allocated() {
    let limited = Limited::new();
    let allocator = limited.allocator();
    limited.set(0);
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        strm.allocator = &allocator;
        strm.total_in = 1;
        strm.total_out = 2;
        let ret = lzma_stream_decoder(&mut strm, u64::MAX, 0);
        assert_eq!(ret, LZMA_MEM_ERROR);
        assert_eq!((strm.total_in, strm.total_out), (0, 0));
    }
}

#[test]
fn progress_without_a_coder_is_the_totals() {
    unsafe {
        let mut strm = live_stream();
        let totals = (strm.total_in, strm.total_out);
        lzma_end(&mut strm);
        let (mut progress_in, mut progress_out) = (0, 0);
        lzma_get_progress(&mut strm, &mut progress_in, &mut progress_out);
        assert_eq!((progress_in, progress_out), totals);
    }
}
