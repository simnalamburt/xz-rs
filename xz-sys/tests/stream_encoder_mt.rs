//! The threaded encoder: reinitialising it while its workers are in any state, and what
//! the threaded decoder makes of its Blocks. The first three tests are
//! test_stream_encoder_mt.c of xz 5.8.5.
#![cfg(all(feature = "parallel", not(target_family = "wasm")))]

mod common;

use std::mem;
use std::ptr;

use common::Limited;
use xz_sys::*;

fn lzma2_options() -> lzma_options_lzma {
    let mut options: lzma_options_lzma = unsafe { mem::zeroed() };
    options.dict_size = 4096;
    options.lc = 3;
    options.pb = 2;
    options.mode = LZMA_MODE_FAST;
    options.nice_len = 8;
    options.mf = LZMA_MF_HC4;
    options
}

fn filters(options: &mut lzma_options_lzma) -> [lzma_filter; 2] {
    [
        lzma_filter {
            id: LZMA_FILTER_LZMA2,
            options: ptr::from_mut(options).cast(),
        },
        lzma_filter {
            id: LZMA_VLI_UNKNOWN,
            options: ptr::null_mut(),
        },
    ]
}

fn mt(filters: &[lzma_filter; 2], threads: u32, block_size: u64, timeout: u32) -> lzma_mt {
    let mut mt: lzma_mt = unsafe { mem::zeroed() };
    mt.threads = threads;
    mt.block_size = block_size;
    mt.timeout = timeout;
    mt.filters = filters.as_ptr();
    mt.check = LZMA_CHECK_CRC32;
    mt
}

unsafe fn set_buffers(strm: &mut lzma_stream, input: &[u8], out: &mut [u8]) {
    strm.next_in = input.as_ptr();
    strm.avail_in = input.len();
    strm.next_out = out.as_mut_ptr();
    strm.avail_out = out.len();
}

// The workers kept their old input buffers, and the main thread wrote past them.
#[test]
fn reinit_with_a_larger_block_size() {
    let mut options = lzma2_options();
    let filters = filters(&mut options);
    let input = [b'x'; 4096];
    let mut out = [0u8; 4096];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        let small = mt(&filters, 1, 5, 0);
        assert_eq!(lzma_stream_encoder_mt(&mut strm, &small), LZMA_OK);
        set_buffers(&mut strm, &input[..12], &mut out);
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);

        let large = mt(&filters, 1, 4 << 20, 0);
        assert_eq!(lzma_stream_encoder_mt(&mut strm, &large), LZMA_OK);
        let ret = loop {
            set_buffers(&mut strm, &input, &mut out);
            let action = if strm.total_in > 2 * large.block_size {
                LZMA_FINISH
            } else {
                LZMA_RUN
            };
            let ret = lzma_code(&mut strm, action);
            if ret != LZMA_OK {
                break ret;
            }
        };
        assert_eq!(ret, LZMA_STREAM_END);
        lzma_end(&mut strm);
    }
}

// A worker told to stop before it had woken up for its Block never went back to
// the free ones. The timeout makes lzma_code return where it would hang.
#[test]
fn reinit_before_the_worker_wakes_up() {
    let mut options = lzma2_options();
    let filters = filters(&mut options);
    let mt = mt(&filters, 1, 5, 1);
    let mut out = [0u8; 4096];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        for _ in 0..200 {
            assert_eq!(lzma_stream_encoder_mt(&mut strm, &mt), LZMA_OK);
            set_buffers(&mut strm, b"abc", &mut out);
            assert_eq!(lzma_code(&mut strm, LZMA_RUN), LZMA_OK);
            assert_eq!(strm.total_in, 3);
        }
        lzma_end(&mut strm);
    }
}

// A worker counted as stopped before it had left its result in the output queue
// and in the progress counters, which by then belonged to the next stream.
#[test]
fn reinit_while_workers_finish() {
    const THREADS: u32 = 4;
    const BLOCK_SIZE: u64 = 5;
    // The encoder takes this much only after it has finished a Block.
    const IN_LIMIT: usize = THREADS as usize * BLOCK_SIZE as usize + 2;

    let mut options = lzma2_options();
    let filters = filters(&mut options);
    let mt = mt(&filters, THREADS, BLOCK_SIZE, 6000);
    let input = [0u8; IN_LIMIT];
    let mut out = [0u8; 4096];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        for _ in 0..10_000 {
            assert_eq!(lzma_stream_encoder_mt(&mut strm, &mt), LZMA_OK);
            set_buffers(&mut strm, &input, &mut out);
            assert_eq!(lzma_code(&mut strm, LZMA_RUN), LZMA_OK);
            assert_eq!(strm.total_in, IN_LIMIT as u64);

            let (mut progress_in, mut progress_out) = (0, 0);
            lzma_get_progress(&mut strm, &mut progress_in, &mut progress_out);
            assert!(progress_in >= BLOCK_SIZE);
            assert!(progress_in <= IN_LIMIT as u64);
        }
        lzma_end(&mut strm);
    }
}

// An allocation can fail in the main thread or in a worker. Either way the next
// use of the same lzma_stream starts afresh.
#[test]
fn reinit_after_an_allocation_failure() {
    let input: Vec<u8> = (0..3000u32).map(|i| (i * i >> 5) as u8).collect();
    let mut options = lzma2_options();
    let filters = filters(&mut options);
    let mt = mt(&filters, 3, 1000, 0);
    let limited = Limited::new();
    let allocator = limited.allocator();
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        strm.allocator = &allocator;
        let mut encode = |left: usize| {
            limited.set(left);
            let mut out = vec![0u8; 8192];
            let mut ret = lzma_stream_encoder_mt(&mut strm, &mt);
            if ret == LZMA_OK {
                set_buffers(&mut strm, &input, &mut out);
                ret = lzma_code(&mut strm, LZMA_FINISH);
            }
            out.truncate(strm.total_out as usize);
            (ret, out)
        };
        let (ret, expected) = encode(usize::MAX);
        assert_eq!(ret, LZMA_STREAM_END);
        let mut failures = 0;
        for left in 0..60 {
            let (ret, _) = encode(left);
            if ret != LZMA_STREAM_END {
                assert_eq!(ret, LZMA_MEM_ERROR);
                failures += 1;
            }
            let (ret, out) = encode(usize::MAX);
            assert_eq!(ret, LZMA_STREAM_END);
            assert!(out == expected);
        }
        assert!(failures > 0);
        lzma_end(&mut strm);
    }
}

#[test]
fn threaded_decoder_reads_the_blocks_of_the_threaded_encoder() {
    let mut options = lzma2_options();
    let filters = filters(&mut options);
    let input: Vec<u8> = (0..3000u32).flat_map(|n| n.to_le_bytes()).collect();
    let mut file = vec![0u8; 2 * input.len()];
    let mut out = vec![0u8; input.len()];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        let encoder = mt(&filters, 2, 4096, 0);
        assert_eq!(lzma_stream_encoder_mt(&mut strm, &encoder), LZMA_OK);
        set_buffers(&mut strm, &input, &mut file);
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        file.truncate(strm.total_out as usize);

        let mut decoder: lzma_mt = mem::zeroed();
        decoder.threads = 2;
        decoder.memlimit_threading = u64::MAX;
        decoder.memlimit_stop = u64::MAX;
        assert_eq!(lzma_stream_decoder_mt(&mut strm, &decoder), LZMA_OK);
        set_buffers(&mut strm, &file, &mut out);
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        assert_eq!(strm.total_out as usize, input.len());
        lzma_end(&mut strm);
    }
    assert!(out == input);
}
