//! Decodes the good test files of xz one byte at a time, as decode_byte_by_byte.c
//! of xz 5.8.5 does.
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
