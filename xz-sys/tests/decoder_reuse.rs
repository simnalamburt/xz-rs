//! Reinitialising a coder: one that failed to allocate memory, and one that has it.
#![cfg(not(target_family = "wasm"))]

mod common;

use std::mem;
use std::ptr;

use common::Limited;
use xz_sys::*;

const DATA: &[u8] = b"Hello, hello, hello! \xe8\x01\x02\x03\x00 and \xe8\x01\x02\x03\x00";
const SMALL: u32 = 4096;
const LARGE: u32 = 1 << 20;

unsafe fn finish(strm: &mut lzma_stream, input: &[u8]) -> (lzma_ret, Vec<u8>) {
    let mut out = vec![0u8; 512];
    strm.next_in = input.as_ptr();
    strm.avail_in = input.len();
    strm.next_out = out.as_mut_ptr();
    strm.avail_out = out.len();
    let ret = unsafe { lzma_code(strm, LZMA_FINISH) };
    out.truncate(512 - strm.avail_out);
    (ret, out)
}

fn options(dict_size: u32) -> lzma_options_lzma {
    unsafe {
        let mut options: lzma_options_lzma = mem::zeroed();
        assert_eq!(lzma_lzma_preset(&mut options, 0), 0);
        options.dict_size = dict_size;
        options
    }
}

/// `DATA` after an encoder that `init` started.
fn encode(init: impl FnOnce(&mut lzma_stream) -> lzma_ret) -> Vec<u8> {
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(init(&mut strm), LZMA_OK);
        let (ret, out) = finish(&mut strm, DATA);
        assert_eq!(ret, LZMA_STREAM_END);
        lzma_end(&mut strm);
        out
    }
}

fn xz(dict_size: u32) -> Vec<u8> {
    let mut lzma2 = options(dict_size);
    let filters = [
        lzma_filter {
            id: LZMA_FILTER_X86,
            options: ptr::null_mut(),
        },
        lzma_filter {
            id: LZMA_FILTER_LZMA2,
            options: ptr::from_mut(&mut lzma2).cast(),
        },
        lzma_filter {
            id: LZMA_VLI_UNKNOWN,
            options: ptr::null_mut(),
        },
    ];
    encode(|strm| unsafe { lzma_stream_encoder(strm, filters.as_ptr(), LZMA_CHECK_CRC64) })
}

fn alone(dict_size: u32) -> Vec<u8> {
    encode(|strm| unsafe { lzma_alone_encoder(strm, &options(dict_size)) })
}

/// There is no encoder for this format. The header and the footer go around the
/// LZMA data of a .lzma file, which has a header of 13 bytes.
fn lzip(dict_size: u32) -> Vec<u8> {
    let lzma = alone(dict_size);
    let mut file = b"LZIP\x01".to_vec();
    file.push(dict_size.ilog2() as u8);
    file.extend_from_slice(&lzma[13..]);
    let crc = unsafe { lzma_crc32(DATA.as_ptr(), DATA.len(), 0) };
    file.extend_from_slice(&crc.to_le_bytes());
    file.extend_from_slice(&(DATA.len() as u64).to_le_bytes());
    let member_size = file.len() as u64 + 8;
    file.extend_from_slice(&member_size.to_le_bytes());
    file
}

/// Alternates between a file with a small and one with a large dictionary, and lets
/// one allocation after the other fail.
fn check(name: &str, small: &[u8], large: &[u8], init: impl Fn(&mut lzma_stream, u32) -> lzma_ret) {
    let limited = Limited::new();
    let allocator = limited.allocator();
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        strm.allocator = &allocator;
        let mut decode = |left: usize, input: &[u8], dict_size: u32| {
            limited.set(left);
            match init(&mut strm, dict_size) {
                LZMA_OK => finish(&mut strm, input),
                ret => (ret, Vec::new()),
            }
        };
        // After the failure comes either the size the decoder had before or the one
        // it could not get.
        for first in [(small, SMALL), (large, LARGE)] {
            decode(usize::MAX, small, SMALL);
            let mut failures = 0;
            loop {
                let (ret, _) = decode(failures, large, LARGE);
                for (input, dict_size) in [first, (small, SMALL)] {
                    let (ret, out) = decode(usize::MAX, input, dict_size);
                    assert_eq!(ret, LZMA_STREAM_END, "{name}, allocation {failures}");
                    assert_eq!(out, DATA, "{name}, allocation {failures}");
                }
                if ret == LZMA_STREAM_END {
                    break;
                }
                assert_eq!(ret, LZMA_MEM_ERROR, "{name}, allocation {failures}");
                failures += 1;
            }
            assert!(failures > 0, "{name}");
        }
        lzma_end(&mut strm);

        // The same with a new stream each time.
        for left in 0.. {
            let mut strm: lzma_stream = mem::zeroed();
            strm.allocator = &allocator;
            limited.set(left);
            let mut ret = init(&mut strm, LARGE);
            if ret == LZMA_OK {
                ret = finish(&mut strm, large).0;
            }
            limited.set(usize::MAX);
            assert_eq!(init(&mut strm, LARGE), LZMA_OK);
            let (ret_retry, out) = finish(&mut strm, large);
            assert_eq!(ret_retry, LZMA_STREAM_END, "{name}, new, allocation {left}");
            assert_eq!(out, DATA);
            lzma_end(&mut strm);
            if ret == LZMA_STREAM_END {
                break;
            }
            assert_eq!(ret, LZMA_MEM_ERROR);
        }
    }
}

#[test]
fn decoders_can_be_reused_after_an_allocation_failure() {
    let formats = [
        ("xz", xz(SMALL), xz(LARGE)),
        ("lzma", alone(SMALL), alone(LARGE)),
        ("lzip", lzip(SMALL), lzip(LARGE)),
    ];
    for (name, small, large) in &formats {
        check(&format!("auto, {name}"), small, large, |strm, _| unsafe {
            lzma_auto_decoder(strm, u64::MAX, 0)
        });
        check(name, small, large, |strm, _| unsafe {
            match *name {
                "xz" => lzma_stream_decoder(strm, u64::MAX, 0),
                "lzma" => lzma_alone_decoder(strm, u64::MAX),
                _ => lzma_lzip_decoder(strm, u64::MAX, 0),
            }
        });
    }
}

#[test]
fn microlzma_decoder_can_be_reused_after_an_allocation_failure() {
    let file = encode(|strm| unsafe { lzma_microlzma_encoder(strm, &options(SMALL)) });
    check("microlzma", &file, &file, |strm, dict_size| unsafe {
        let uncomp_size = DATA.len() as u64;
        lzma_microlzma_decoder(strm, file.len() as u64, uncomp_size, 1, dict_size)
    });
}

/// Runs the same coder twice in one stream, the second time without an allocator that works.
fn check_second_use(name: &str, input: &[u8], init: impl Fn(&mut lzma_stream) -> lzma_ret) {
    let limited = Limited::new();
    let allocator = limited.allocator();
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        strm.allocator = &allocator;
        assert_eq!(init(&mut strm), LZMA_OK, "{name}");
        let first = finish(&mut strm, input);
        assert_eq!(first.0, LZMA_STREAM_END, "{name}");
        limited.set(0);
        assert_eq!(init(&mut strm), LZMA_OK, "{name}");
        assert_eq!(finish(&mut strm, input), first, "{name}");
        lzma_end(&mut strm);
    }
}

// A coder keeps its memory if the same function sets it up again. That must not depend on
// the address of the function, which Miri makes different from one use to the next.
#[test]
fn a_second_use_takes_the_memory_of_the_first() {
    let options = options(SMALL);
    let lzma = alone(SMALL);
    let microlzma = encode(|strm| unsafe { lzma_microlzma_encoder(strm, &options) });
    let mut lzma2 = options;
    let filters = [
        lzma_filter {
            id: LZMA_FILTER_X86,
            options: ptr::null_mut(),
        },
        lzma_filter {
            id: LZMA_FILTER_LZMA2,
            options: ptr::from_mut(&mut lzma2).cast(),
        },
        lzma_filter {
            id: LZMA_VLI_UNKNOWN,
            options: ptr::null_mut(),
        },
    ];
    let raw = encode(|strm| unsafe { lzma_raw_encoder(strm, filters.as_ptr()) });

    check_second_use(".lzma encoder", DATA, |strm| unsafe {
        lzma_alone_encoder(strm, &options)
    });
    check_second_use(".lzma decoder", &lzma, |strm| unsafe {
        lzma_alone_decoder(strm, u64::MAX)
    });
    check_second_use(".lzma, auto decoder", &lzma, |strm| unsafe {
        lzma_auto_decoder(strm, u64::MAX, 0)
    });
    check_second_use(".lz decoder", &lzip(SMALL), |strm| unsafe {
        lzma_lzip_decoder(strm, u64::MAX, 0)
    });
    check_second_use("MicroLZMA encoder", DATA, |strm| unsafe {
        lzma_microlzma_encoder(strm, &options)
    });
    check_second_use("MicroLZMA decoder", &microlzma, |strm| unsafe {
        let uncomp_size = DATA.len() as u64;
        lzma_microlzma_decoder(strm, microlzma.len() as u64, uncomp_size, 1, SMALL)
    });
    check_second_use("raw encoder", DATA, |strm| unsafe {
        lzma_raw_encoder(strm, filters.as_ptr())
    });
    check_second_use("raw decoder", &raw, |strm| unsafe {
        lzma_raw_decoder(strm, filters.as_ptr())
    });
}
