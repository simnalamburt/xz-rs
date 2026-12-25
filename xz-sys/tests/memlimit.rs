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

/// `DATA` as a .lzma file, or as a .lz file, for which there is no encoder: its header
/// and footer go around the LZMA data of a .lzma file with its header of 13 bytes.
fn lzma(lzip: bool) -> Vec<u8> {
    const DICT_SIZE: u32 = 1 << 20;
    let mut lzma = vec![0u8; 256];
    unsafe {
        let mut options: lzma_options_lzma = mem::zeroed();
        assert_eq!(lzma_lzma_preset(&mut options, 0), 0);
        options.dict_size = DICT_SIZE;
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(lzma_alone_encoder(&mut strm, &options), LZMA_OK);
        assert_eq!(finish(&mut strm, DATA, &mut lzma), LZMA_STREAM_END);
        lzma.truncate(strm.total_out as usize);
        lzma_end(&mut strm);
    }
    if !lzip {
        return lzma;
    }
    let mut file = b"LZIP\x01".to_vec();
    file.push(DICT_SIZE.ilog2() as u8);
    file.extend_from_slice(&lzma[13..]);
    let crc = unsafe { lzma_crc32(DATA.as_ptr(), DATA.len(), 0) };
    file.extend_from_slice(&crc.to_le_bytes());
    file.extend_from_slice(&(DATA.len() as u64).to_le_bytes());
    let member_size = file.len() as u64 + 8;
    file.extend_from_slice(&member_size.to_le_bytes());
    file
}

/// What a decoder reports before it knows the filters.
const BASE: u64 = 32 << 10;

fn check_reinit(name: &str, file: &[u8], init: impl Fn(&mut lzma_stream, u64) -> lzma_ret) {
    let mut out = [0u8; 64];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(init(&mut strm, u64::MAX), LZMA_OK);
        assert_eq!(lzma_memusage(&strm), BASE, "{name}");
        assert_eq!(finish(&mut strm, file, &mut out), LZMA_STREAM_END);
        let memusage = lzma_memusage(&strm);
        assert!(memusage > BASE, "{name}");

        // The decoder of the first use is still there, and counts.
        assert_eq!(init(&mut strm, memusage), LZMA_OK);
        assert_eq!(lzma_memusage(&strm), memusage, "{name}");
        assert_eq!(lzma_memlimit_get(&strm), memusage, "{name}");
        let ret = lzma_memlimit_set(&mut strm, memusage - 1);
        assert_eq!(ret, LZMA_MEMLIMIT_ERROR, "{name}");
        assert_eq!(lzma_memlimit_set(&mut strm, memusage + 1), LZMA_OK);
        assert_eq!(lzma_memlimit_get(&strm), memusage + 1, "{name}");
        assert_eq!(finish(&mut strm, file, &mut out), LZMA_STREAM_END);

        // It goes away if it is over the new limit.
        assert_eq!(init(&mut strm, memusage - 1), LZMA_OK);
        assert_eq!(lzma_memusage(&strm), BASE, "{name}");
        assert_eq!(lzma_memlimit_get(&strm), memusage - 1, "{name}");
        assert_eq!(finish(&mut strm, file, &mut out), LZMA_MEMLIMIT_ERROR);
        assert_eq!(lzma_memusage(&strm), memusage, "{name}");
        assert_eq!(lzma_memlimit_set(&mut strm, memusage), LZMA_OK);
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        assert_eq!(out[..DATA.len()], *DATA, "{name}");
        lzma_end(&mut strm);
    }
}

#[test]
fn memory_of_an_earlier_use_counts_until_it_is_freed() {
    let files = [("xz", xz()), ("lzma", lzma(false)), ("lzip", lzma(true))];
    for (name, file) in &files {
        check_reinit(name, file, |strm, memlimit| unsafe {
            match *name {
                "xz" => lzma_stream_decoder(strm, memlimit, 0),
                "lzma" => lzma_alone_decoder(strm, memlimit),
                _ => lzma_lzip_decoder(strm, memlimit, 0),
            }
        });
        check_reinit(&format!("auto, {name}"), file, |strm, memlimit| unsafe {
            lzma_auto_decoder(strm, memlimit, 0)
        });
    }
    // Without a size in the Block Header, this decoder does not use threads and may
    // keep the decoder of the Block.
    #[cfg(feature = "parallel")]
    {
        let mut out = vec![0u8; 256];
        unsafe {
            let mut strm: lzma_stream = mem::zeroed();
            let ret = lzma_easy_encoder(&mut strm, 0, LZMA_CHECK_CRC32);
            assert_eq!(ret, LZMA_OK);
            assert_eq!(finish(&mut strm, DATA, &mut out), LZMA_STREAM_END);
            out.truncate(strm.total_out as usize);
            lzma_end(&mut strm);
        }
        check_reinit("xz, threaded", &out, |strm, memlimit| unsafe {
            let mut mt: lzma_mt = mem::zeroed();
            mt.threads = 1;
            mt.memlimit_threading = memlimit;
            mt.memlimit_stop = memlimit;
            lzma_stream_decoder_mt(strm, &mt)
        });
    }
}
