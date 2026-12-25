//! Raw encoding and decoding.
#![cfg(not(target_family = "wasm"))]

use std::{mem, ptr};

use xz_sys::*;

fn lzma2(options: &mut lzma_options_lzma) -> [lzma_filter; 2] {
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

fn preset(preset: u32) -> lzma_options_lzma {
    unsafe {
        let mut options: lzma_options_lzma = mem::zeroed();
        assert_eq!(lzma_lzma_preset(&mut options, preset), 0);
        options
    }
}

/// Text that repeats words at many distances.
fn payload(size: usize) -> Vec<u8> {
    let words: [&[u8]; 8] = [
        b"xz ",
        b"match ",
        b"finder ",
        b"ab",
        b"aab",
        b"\0\0\0\0",
        b"hash",
        b"binary tree ",
    ];
    let mut state = 1u32;
    let mut data = Vec::new();
    while data.len() < size {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12345);
        data.extend_from_slice(words[(state >> 16) as usize % words.len()]);
        if (state >> 24).is_multiple_of(5) {
            data.push((state >> 8) as u8);
        }
    }
    data.truncate(size);
    data
}

/// Encodes `input`, flushing in the middle of it.
fn encode(filters: &[lzma_filter], input: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; input.len() * 2 + 1024];
    let (first, second) = input.split_at(input.len() / 2);
    unsafe {
        let mut strm: lzma_stream = mem::zeroed();
        assert_eq!(lzma_raw_encoder(&mut strm, filters.as_ptr()), LZMA_OK);
        strm.next_out = out.as_mut_ptr();
        strm.avail_out = out.len();
        for (part, action) in [(first, LZMA_SYNC_FLUSH), (second, LZMA_FINISH)] {
            strm.next_in = part.as_ptr();
            strm.avail_in = part.len();
            assert_eq!(lzma_code(&mut strm, action), LZMA_STREAM_END);
        }
        out.truncate(strm.total_out as usize);
        lzma_end(&mut strm);
    }
    out
}

fn decode(filters: &[lzma_filter], input: &[u8], size: usize) -> (lzma_ret, Vec<u8>) {
    let mut out = vec![0u8; size];
    let (mut in_pos, mut out_pos) = (0, 0);
    let ret = unsafe {
        lzma_raw_buffer_decode(
            filters.as_ptr(),
            ptr::null(),
            input.as_ptr(),
            &mut in_pos,
            input.len(),
            out.as_mut_ptr(),
            &mut out_pos,
            size,
        )
    };
    if ret == LZMA_OK {
        assert_eq!(in_pos, input.len());
    }
    out.truncate(out_pos);
    (ret, out)
}

// The presets use HC4 and BT4 only, so the others need a test of their own.
#[test]
#[cfg_attr(
    miri,
    ignore = "the encoder copies uninitialized optimum entries, as in C"
)]
fn every_match_finder_round_trips() {
    let input = payload(60_000);
    for mf in [
        LZMA_MF_HC3,
        LZMA_MF_HC4,
        LZMA_MF_BT2,
        LZMA_MF_BT3,
        LZMA_MF_BT4,
    ] {
        for mode in [LZMA_MODE_FAST, LZMA_MODE_NORMAL] {
            for nice_len in [4, 32, 273] {
                let mut options = preset(6);
                options.dict_size = 1 << 14;
                options.mf = mf;
                options.mode = mode;
                options.nice_len = nice_len;
                let filters = lzma2(&mut options);
                let encoded = encode(&filters, &input);
                assert!(encoded.len() < input.len());
                let (ret, decoded) = decode(&filters, &encoded, input.len());
                assert_eq!(ret, LZMA_OK, "mf {mf:#x} mode {mode} nice_len {nice_len}");
                assert!(decoded == input, "mf {mf:#x} mode {mode} nice {nice_len}");
            }
        }
    }
}

// test_preset_dict of test_raw.c. The match finders used to compare bytes after
// the dictionary that nothing had initialized. That changed no answer, so only
// Miri and Valgrind see it.
#[test]
fn preset_dictionary_round_trips() {
    let preset_dict = [1u8, 2, 3, 4, 1, 2, 3, 4];
    let input = [1u8, 2, 3, 4, 1, 2, 3, 4, 9, 0, 0, 0, 0, 0, 0, 0];
    let mut options = preset(4);
    options.dict_size = 4096;
    options.nice_len = 4;
    options.preset_dict = preset_dict.as_ptr();
    options.preset_dict_size = preset_dict.len() as u32;

    let filters = lzma2(&mut options);
    let mut encoded = [0u8; 128];
    let mut size = 0;
    let ret = unsafe {
        lzma_raw_buffer_encode(
            filters.as_ptr(),
            ptr::null(),
            input.as_ptr(),
            input.len(),
            encoded.as_mut_ptr(),
            &mut size,
            encoded.len(),
        )
    };
    assert_eq!(ret, LZMA_OK);
    let encoded = &encoded[..size];
    assert_eq!(
        decode(&filters, encoded, input.len()),
        (LZMA_OK, input.to_vec())
    );

    // The raw stream doesn't start with a dictionary reset, so it needs the
    // dictionary.
    options.preset_dict = ptr::null();
    options.preset_dict_size = 0;
    let filters = lzma2(&mut options);
    assert_eq!(decode(&filters, encoded, input.len()).0, LZMA_DATA_ERROR);
}
