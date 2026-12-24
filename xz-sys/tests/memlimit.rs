//! What the decoders report as memory usage, and the limits they accept.
#![cfg(not(target_family = "wasm"))]

use std::mem;
use std::ptr;

use xz_sys::*;

const DATA: &[u8] = b"Hello World!\n";

unsafe fn finish(strm: &mut lzma_stream, input: &[u8], out: &mut [u8]) -> lzma_ret {
    strm.next_in = input.as_ptr();
    strm.avail_in = input.len();
    strm.next_out = out.as_mut_ptr();
    strm.avail_out = out.len();
    unsafe { lzma_code(strm, LZMA_FINISH) }
}

fn xz() -> Vec<u8> {
    let mut out = vec![0u8; 256];
    let mut out_pos = 0;
    unsafe {
        let ret = lzma_easy_buffer_encode(
            0,
            LZMA_CHECK_CRC32,
            ptr::null(),
            DATA.as_ptr(),
            DATA.len(),
            out.as_mut_ptr(),
            &mut out_pos,
            out.len(),
        );
        assert_eq!(ret, LZMA_OK);
    }
    out.truncate(out_pos);
    out
}

// lzma_memusage told a value below what the decoder needed, lzma_memlimit_set took
// it, and lzma_code failed again.
#[test]
#[cfg(feature = "parallel")]
fn threaded_decoder_reports_what_the_next_block_needs() {
    // Higher than what is reported at least, and still too low.
    const TOO_LOW: u64 = 50_000;
    let file = xz();
    let mut out = [0u8; 64];
    unsafe {
        let mut mt: lzma_mt = mem::zeroed();
        mt.threads = 1;
        mt.memlimit_threading = TOO_LOW;
        mt.memlimit_stop = TOO_LOW;
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(lzma_stream_decoder_mt(&mut strm, &mt), LZMA_OK);
        assert_eq!(finish(&mut strm, &file, &mut out), LZMA_MEMLIMIT_ERROR);

        let memusage = lzma_memusage(&strm);
        assert!(memusage > TOO_LOW);
        assert_eq!(lzma_memlimit_get(&strm), TOO_LOW);
        let ret = lzma_memlimit_set(&mut strm, memusage - 1);
        assert_eq!(ret, LZMA_MEMLIMIT_ERROR);
        assert_eq!(lzma_memlimit_set(&mut strm, memusage), LZMA_OK);
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        assert_eq!(out[..DATA.len()], *DATA);
        lzma_end(&mut strm);
    }
}
