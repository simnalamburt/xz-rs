#![cfg(not(target_family = "wasm"))]

//! xz-core takes a filter chain as a slice. C passes an array that
//! `LZMA_VLI_UNKNOWN` ends, or NULL, and xz-sys turns one into the other. These
//! are the answers C gives at the edges of that contract.

use std::mem::MaybeUninit;
use std::{mem, ptr};

use xz_sys::*;

const END: lzma_filter = lzma_filter {
    id: LZMA_VLI_UNKNOWN,
    options: ptr::null_mut(),
};

fn x86() -> lzma_filter {
    lzma_filter {
        id: LZMA_FILTER_X86,
        options: ptr::null_mut(),
    }
}

fn preset(preset: u32) -> lzma_options_lzma {
    unsafe {
        let mut options: lzma_options_lzma = mem::zeroed();
        assert_eq!(lzma_lzma_preset(&mut options, preset), 0);
        options
    }
}

fn lzma2(options: &mut lzma_options_lzma) -> lzma_filter {
    lzma_filter {
        id: LZMA_FILTER_LZMA2,
        options: ptr::from_mut(options).cast(),
    }
}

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

#[test]
fn a_null_or_empty_chain_ends_the_stream() {
    unsafe {
        for filters in [ptr::null(), &END as *const _] {
            type Init = unsafe fn(*mut lzma_stream, *const lzma_filter) -> lzma_ret;
            let inits: [Init; 3] = [
                |s, f| lzma_stream_encoder(s, f, LZMA_CHECK_CRC32),
                |s, f| lzma_raw_encoder(s, f),
                |s, f| lzma_raw_decoder(s, f),
            ];
            for init in inits {
                let mut strm = live_stream();
                assert_eq!(init(&mut strm, filters), LZMA_PROG_ERROR);
                assert!(strm.internal.is_null());
                assert_eq!((strm.total_in, strm.total_out), (0, 0));
            }
            assert_eq!(lzma_raw_encoder_memusage(filters), u64::MAX);
            assert_eq!(lzma_raw_decoder_memusage(filters), u64::MAX);
            assert_eq!(lzma_mt_block_size(filters), u64::MAX);
        }
        lzma_filters_free(ptr::null_mut(), ptr::null());
    }
}

/// C tests whether the coder can be updated before it looks at the filters.
#[test]
fn filters_update_answers_null_after_the_coder() {
    unsafe {
        let mut strm = live_stream();
        assert_eq!(
            lzma_filters_update(&mut strm, ptr::null()),
            LZMA_OPTIONS_ERROR
        );
        assert!(!strm.internal.is_null());
        assert_eq!(lzma_stream_decoder(&mut strm, u64::MAX, 0), LZMA_OK);
        assert_eq!(lzma_filters_update(&mut strm, ptr::null()), LZMA_PROG_ERROR);
        lzma_end(&mut strm);
    }
}

#[test]
fn filters_copy_rejects_null_and_accepts_an_empty_chain() {
    unsafe {
        let mut dest = [x86(); 2];
        let copy = |src, dest| lzma_filters_copy(src, dest, ptr::null());
        assert_eq!(copy(ptr::null(), dest.as_mut_ptr()), LZMA_PROG_ERROR);
        assert_eq!(copy(&END, ptr::null_mut()), LZMA_PROG_ERROR);
        assert_eq!(dest[0].id, LZMA_FILTER_X86);
        assert_eq!(copy(&END, dest.as_mut_ptr()), LZMA_OK);
        assert_eq!(dest[0].id, LZMA_VLI_UNKNOWN);
        assert_eq!(dest[1].id, LZMA_FILTER_X86, "wrote past the chain");
    }
}

/// `dest` needs room for the chain and no more, may be uninitialised, and may
/// be `src`: then the options are replaced by copies.
#[test]
fn filters_copy_writes_only_the_chain() {
    unsafe {
        let mut options = preset(1);
        let src = [x86(), lzma2(&mut options), END];
        let mut dest = Box::new([const { MaybeUninit::<lzma_filter>::uninit() }; 3]);
        let dest: *mut lzma_filter = dest.as_mut_ptr().cast();
        assert_eq!(lzma_filters_copy(src.as_ptr(), dest, ptr::null()), LZMA_OK);
        assert_eq!((*dest).id, LZMA_FILTER_X86);
        assert_eq!((*dest.add(1)).id, LZMA_FILTER_LZMA2);
        assert_ne!((*dest.add(1)).options, src[1].options);
        assert_eq!((*dest.add(2)).id, LZMA_VLI_UNKNOWN);
        lzma_filters_free(dest, ptr::null());
        assert_eq!((*dest).id, LZMA_VLI_UNKNOWN);

        let mut chain = src;
        let chain = chain.as_mut_ptr();
        assert_eq!(lzma_filters_copy(chain, chain, ptr::null()), LZMA_OK);
        assert_ne!((*chain.add(1)).options, src[1].options);
        lzma_filters_free(chain, ptr::null());
    }
}

/// C stops at the fifth entry of a chain that has not ended, so the array need
/// not go on after it.
#[test]
fn five_filters_are_too_many() {
    unsafe {
        let chain = [x86(); 5];
        let mut dest = [END; 5];
        assert_eq!(
            lzma_filters_copy(chain.as_ptr(), dest.as_mut_ptr(), ptr::null()),
            LZMA_OPTIONS_ERROR
        );
        assert_eq!(dest[0].id, LZMA_VLI_UNKNOWN);

        let mut options = preset(1);
        let chain = [x86(), x86(), x86(), x86(), lzma2(&mut options), END];
        assert_eq!(lzma_raw_encoder_memusage(chain.as_ptr()), u64::MAX);
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(
            lzma_raw_encoder(&mut strm, chain.as_ptr()),
            LZMA_OPTIONS_ERROR
        );
        // C has no limit here.
        assert_eq!(
            lzma_mt_block_size(chain.as_ptr()),
            lzma_mt_block_size(chain[4..].as_ptr())
        );
        assert_ne!(lzma_mt_block_size(chain.as_ptr()), u64::MAX);
    }
}

/// Without input there is no Block, so C never looks at the filters.
#[test]
fn stream_buffer_encode_tells_null_from_an_empty_chain() {
    unsafe {
        let mut out = [0u8; 256];
        let mut options = preset(1);
        let mut five = [x86(), x86(), x86(), x86(), lzma2(&mut options), END];
        let mut encode = |filters, in_size| {
            let mut out_pos = 0;
            let ret = lzma_stream_buffer_encode(
                filters,
                LZMA_CHECK_CRC32,
                ptr::null(),
                [0u8; 8].as_ptr(),
                in_size,
                out.as_mut_ptr(),
                &mut out_pos,
                out.len(),
            );
            (ret, out_pos)
        };
        let mut end = END;
        assert_eq!(encode(ptr::null_mut(), 0), (LZMA_PROG_ERROR, 0));
        assert_eq!(encode(&mut end, 0), (LZMA_OK, 32));
        assert_eq!(encode(&mut end, 8), (LZMA_PROG_ERROR, 0));
        assert_eq!(encode(five.as_mut_ptr(), 0), (LZMA_OK, 32));
        assert_eq!(encode(five.as_mut_ptr(), 8), (LZMA_PROG_ERROR, 0));
    }
}
