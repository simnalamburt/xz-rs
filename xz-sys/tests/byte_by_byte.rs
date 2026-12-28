//! Decodes the good test files of xz one byte at a time, as decode_byte_by_byte.c
//! of xz 5.8.5 does, and all of the test files a few bytes at a time.
#![cfg(not(target_family = "wasm"))]

use std::fs;
use std::mem;
use std::path::Path;

use xz_sys::*;

/// Gives the decoder `step` bytes of input and of output space at a time.
fn decode(input: &[u8], step: usize) -> Result<Vec<u8>, lzma_ret> {
    let mut decoded = Vec::new();
    let mut out = vec![0u8; step];
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        let ret = lzma_auto_decoder(&mut strm, u64::MAX, LZMA_CONCATENATED);
        assert_eq!(ret, LZMA_OK);
        let mut chunks = input.chunks(step);
        let ret = 'input: loop {
            let action = match chunks.next() {
                Some(chunk) => {
                    strm.next_in = chunk.as_ptr();
                    strm.avail_in = chunk.len();
                    LZMA_RUN
                }
                None => LZMA_FINISH,
            };
            loop {
                strm.next_out = out.as_mut_ptr();
                strm.avail_out = step;
                let ret = lzma_code(&mut strm, action);
                decoded.extend_from_slice(&out[..step - strm.avail_out]);
                if ret != LZMA_OK {
                    break 'input ret;
                }
                if strm.avail_out != 0 {
                    break;
                }
            }
        };
        let total_in = strm.total_in;
        lzma_end(&mut strm);
        if ret != LZMA_STREAM_END {
            return Err(ret);
        }
        assert_eq!(total_in, input.len() as u64);
    }
    Ok(decoded)
}

// good-known_size-with_eopm.lzma needs the decoder to remember between two calls
// that the end marker is allowed.
#[test]
fn good_files_decode_byte_by_byte() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/xz/tests/files");
    let mut files = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        let is_compressed = path
            .extension()
            .is_some_and(|e| e == "xz" || e == "lzma" || e == "lz");
        if !name.starts_with("good-") || !is_compressed || name.contains("trailing") {
            continue;
        }
        let input = fs::read(&path).unwrap();
        let expected = decode(&input, 1 << 20);
        assert!(expected.is_ok(), "{name}: {expected:?}");
        assert!(decode(&input, 1) == expected, "{name}");
        files += 1;
    }
    assert!(files >= 30, "{files}");
}

/// Gives the decoder the next number of bytes of input from `steps` in each call, and at
/// most `out_step` bytes of output space at a time. Returns how far it was after each number
/// of bytes, what it returned last, and the output.
fn trace(input: &[u8], steps: &[usize], out_step: usize) -> (Vec<(u64, u64)>, lzma_ret, Vec<u8>) {
    let mut trace = Vec::new();
    let mut decoded = Vec::new();
    let mut out = vec![0u8; out_step];
    let mut ret;
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        ret = lzma_auto_decoder(&mut strm, u64::MAX, 0);
        assert_eq!(ret, LZMA_OK);
        let mut steps = steps.iter().cycle();
        let mut rest = input;
        while ret == LZMA_OK && !rest.is_empty() {
            let chunk;
            (chunk, rest) = rest.split_at((*steps.next().unwrap()).min(rest.len()));
            // In a buffer of its own, so that Miri sees every read behind the end.
            let chunk = chunk.to_vec();
            strm.next_in = chunk.as_ptr();
            strm.avail_in = chunk.len();
            loop {
                strm.next_out = out.as_mut_ptr();
                strm.avail_out = out_step;
                ret = lzma_code(&mut strm, LZMA_RUN);
                decoded.extend_from_slice(&out[..out_step - strm.avail_out]);
                if ret != LZMA_OK || strm.avail_out != 0 {
                    break;
                }
            }
            trace.push((strm.total_in, strm.total_out));
        }
        lzma_end(&mut strm);
    }
    (trace, ret, decoded)
}

// After the same number of bytes, the decoder has to be at the same place in the output,
// however these bytes were divided. With one byte in each call, there is only the code that
// can stop at every bit. With more, there is also code that decodes a whole symbol and takes
// it back when its end is missing.
#[test]
fn all_files_decode_alike_with_a_few_bytes_at_a_time() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../vendor/xz/tests/files");
    let mut files = 0;
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        if !path
            .extension()
            .is_some_and(|e| e == "xz" || e == "lzma" || e == "lz")
        {
            continue;
        }
        let input = fs::read(&path).unwrap();
        let (places, last_ret, decoded) = trace(&input, &[1], 1 << 12);
        let compare = |steps: &[usize], out_step: usize| {
            let (other_places, other_ret, other_decoded) = trace(&input, steps, out_step);
            assert_eq!(other_ret, last_ret, "{name} {steps:?} {out_step}");
            assert!(other_decoded == decoded, "{name} {steps:?} {out_step}");
            for place in other_places {
                assert!(
                    places.binary_search(&place).is_ok(),
                    "{name} {steps:?} {out_step}: {place:?}"
                );
            }
        };
        for step in 2..=24 {
            compare(&[step], 1 << 12);
        }
        for out_step in [1, 2, 3, 7, 20, 300] {
            compare(&[1, 5, 2, 24, 3, 1, 1, 9], out_step);
        }
        files += 1;
    }
    assert!(files >= 60, "{files}");
}
