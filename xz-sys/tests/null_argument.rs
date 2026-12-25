#![cfg(not(target_family = "wasm"))]

//! xz-core takes these arguments by reference, so the NULL answer C gives for
//! each of them lives in xz-sys alone. `null_stream.rs` covers a NULL `strm`;
//! this covers a NULL argument, including the stream teardown that
//! `lzma_next_strm_init` performs before the error reaches the caller.

use std::{mem, ptr};

use xz_core::types::{LZMA_CHECK_CRC32, LZMA_OK, LZMA_PROG_ERROR, lzma_index, lzma_ret};
use xz_sys::*;

const MEMLIMIT: u64 = u64::MAX;

/// A stream that has already coded ten bytes, so a missing teardown shows.
unsafe fn live_stream() -> lzma_stream {
    let input = [0u8; 10];
    let mut out = [0u8; 256];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(lzma_easy_encoder(&mut strm, 0, LZMA_CHECK_CRC32), LZMA_OK);
        strm.next_in = input.as_ptr();
        strm.avail_in = input.len();
        strm.next_out = out.as_mut_ptr();
        strm.avail_out = out.len();
        assert_eq!(lzma_code(&mut strm, LZMA_RUN), LZMA_OK);
        assert_eq!(strm.total_in, 10);
        strm
    }
}

unsafe fn assert_rejected_and_ended(name: &str, init: unsafe fn(*mut lzma_stream) -> lzma_ret) {
    unsafe {
        let mut strm = live_stream();
        assert_eq!(init(&mut strm), LZMA_PROG_ERROR, "{name}");
        assert!(strm.internal.is_null(), "{name} left the coder allocated");
        assert_eq!((strm.total_in, strm.total_out), (0, 0), "{name}");
        lzma_end(&mut strm);
    }
}

#[test]
fn a_null_argument_ends_the_stream() {
    unsafe {
        assert_rejected_and_ended("block_encoder", |s| lzma_block_encoder(s, ptr::null_mut()));
        assert_rejected_and_ended("block_decoder", |s| lzma_block_decoder(s, ptr::null_mut()));
        assert_rejected_and_ended("index_encoder", |s| lzma_index_encoder(s, ptr::null()));
        assert_rejected_and_ended("index_decoder", |s| {
            lzma_index_decoder(s, ptr::null_mut(), MEMLIMIT)
        });
        assert_rejected_and_ended("file_info_decoder", |s| {
            lzma_file_info_decoder(s, ptr::null_mut(), MEMLIMIT, 100)
        });
        #[cfg(feature = "parallel")]
        assert_rejected_and_ended("stream_encoder_mt", |s| {
            lzma_stream_encoder_mt(s, ptr::null())
        });
        #[cfg(feature = "parallel")]
        assert_rejected_and_ended("stream_decoder_mt", |s| {
            lzma_stream_decoder_mt(s, ptr::null())
        });
    }
}

#[test]
fn block_functions_answer_a_null_block() {
    let input = [0u8; 8];
    let mut out = [0u8; 64];
    let (mut in_pos, mut out_pos) = (0, 0);
    unsafe {
        assert_eq!(lzma_block_unpadded_size(ptr::null()), 0);
        assert_eq!(lzma_block_total_size(ptr::null()), 0);
        let results = [
            lzma_block_compressed_size(ptr::null_mut(), 100),
            lzma_block_buffer_encode(
                ptr::null_mut(),
                ptr::null(),
                input.as_ptr(),
                8,
                out.as_mut_ptr(),
                &mut out_pos,
                64,
            ),
            lzma_block_uncomp_encode(
                ptr::null_mut(),
                input.as_ptr(),
                8,
                out.as_mut_ptr(),
                &mut out_pos,
                64,
            ),
            lzma_block_buffer_decode(
                ptr::null_mut(),
                ptr::null(),
                input.as_ptr(),
                &mut in_pos,
                8,
                out.as_mut_ptr(),
                &mut out_pos,
                64,
            ),
        ];
        assert_eq!(results, [LZMA_PROG_ERROR; 4]);
    }
    assert_eq!((in_pos, out_pos), (0, 0));
}

#[test]
fn index_buffer_decode_clears_the_index_before_rejecting() {
    let mut idx: *mut lzma_index = ptr::dangling_mut();
    let (mut memlimit, mut pos) = (MEMLIMIT, 0);
    unsafe {
        assert_eq!(
            lzma_index_buffer_decode(
                ptr::null_mut(),
                &mut memlimit,
                ptr::null(),
                [0u8; 8].as_ptr(),
                &mut pos,
                8,
            ),
            LZMA_PROG_ERROR
        );
        assert_eq!(
            lzma_index_buffer_decode(
                &mut idx,
                ptr::null_mut(),
                ptr::null(),
                [0u8; 8].as_ptr(),
                &mut pos,
                8,
            ),
            LZMA_PROG_ERROR
        );
    }
    assert!(idx.is_null());
}

#[cfg(feature = "parallel")]
#[test]
fn encoder_mt_memusage_answers_null_options() {
    unsafe { assert_eq!(lzma_stream_encoder_mt_memusage(ptr::null()), u64::MAX) }
}
