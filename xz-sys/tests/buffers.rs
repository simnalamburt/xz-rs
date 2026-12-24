#![cfg(not(target_family = "wasm"))]

//! xz-core takes the buffers of the single-call functions as slices. xz-sys makes
//! them from C's pointers, positions and sizes, and answers the ones C rejects.
//! These are C's answers, and the buffers that C accepts and a slice does not:
//! NULL with nothing left, uninitialised output, and input and output that share
//! memory.

use std::mem::MaybeUninit;
use std::{mem, ptr};

use xz_sys::*;

const NO_ALLOC: *const lzma_allocator = ptr::null();
const TEXT: &[u8] = b"liblzma liblzma liblzma liblzma liblzma liblzma";

fn preset() -> lzma_options_lzma {
    unsafe {
        let mut options: lzma_options_lzma = mem::zeroed();
        assert_eq!(lzma_lzma_preset(&mut options, 1), 0);
        options
    }
}

/// The filters of the raw and Block functions.
fn chain(options: &mut lzma_options_lzma) -> [lzma_filter; 2] {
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

fn block(filters: *mut lzma_filter) -> lzma_block {
    let mut block: lzma_block = unsafe { mem::zeroed() };
    block.check = LZMA_CHECK_CRC32;
    block.filters = filters;
    block
}

/// `(input, in_size, out, out_pos, out_size)`
type Encode<'a> = Box<dyn FnMut(*const u8, usize, *mut u8, *mut usize, usize) -> lzma_ret + 'a>;

fn with_encoders(mut test: impl FnMut(&str, Encode)) {
    let mut options = preset();
    let mut chain = chain(&mut options);
    let filters = chain.as_mut_ptr();
    let mut block = block(filters);
    let block: *mut lzma_block = &mut block;
    unsafe {
        test(
            "easy",
            Box::new(|i, n, o, p, s| {
                lzma_easy_buffer_encode(1, LZMA_CHECK_CRC32, NO_ALLOC, i, n, o, p, s)
            }),
        );
        test(
            "stream",
            Box::new(|i, n, o, p, s| {
                lzma_stream_buffer_encode(filters, LZMA_CHECK_CRC32, NO_ALLOC, i, n, o, p, s)
            }),
        );
        test(
            "raw",
            Box::new(|i, n, o, p, s| lzma_raw_buffer_encode(filters, NO_ALLOC, i, n, o, p, s)),
        );
        test(
            "block",
            Box::new(|i, n, o, p, s| lzma_block_buffer_encode(block, NO_ALLOC, i, n, o, p, s)),
        );
        test(
            "uncomp",
            Box::new(|i, n, o, p, s| lzma_block_uncomp_encode(block, i, n, o, p, s)),
        );
    }
}

/// `(input, in_pos, in_size, out, out_pos, out_size)`
type Decode<'a> =
    Box<dyn FnMut(*const u8, *mut usize, usize, *mut u8, *mut usize, usize) -> lzma_ret + 'a>;

/// Calls `test` with each decoder and `TEXT` encoded for it.
fn with_decoders(mut test: impl FnMut(&str, &[u8], Decode)) {
    let encoded = |encode: &mut dyn FnMut(*mut u8, *mut usize, usize) -> lzma_ret| {
        let mut out = vec![0; 256];
        let mut out_pos = 0;
        assert_eq!(encode(out.as_mut_ptr(), &mut out_pos, 256), LZMA_OK);
        out.truncate(out_pos);
        out
    };
    let (input, size) = (TEXT.as_ptr(), TEXT.len());
    let mut options = preset();
    let mut chain = chain(&mut options);
    let filters = chain.as_mut_ptr();
    unsafe {
        let data = encoded(&mut |o, p, s| {
            lzma_easy_buffer_encode(1, LZMA_CHECK_CRC32, NO_ALLOC, input, size, o, p, s)
        });
        let mut memlimit = u64::MAX;
        test(
            "stream",
            &data,
            Box::new(|i, ip, n, o, op, s| {
                lzma_stream_buffer_decode(&mut memlimit, 0, NO_ALLOC, i, ip, n, o, op, s)
            }),
        );
        let data =
            encoded(&mut |o, p, s| lzma_raw_buffer_encode(filters, NO_ALLOC, input, size, o, p, s));
        test(
            "raw",
            &data,
            Box::new(|i, ip, n, o, op, s| {
                lzma_raw_buffer_decode(filters, NO_ALLOC, i, ip, n, o, op, s)
            }),
        );
        let mut block = block(filters);
        let data = encoded(&mut |o, p, s| {
            lzma_block_buffer_encode(&mut block, NO_ALLOC, input, size, o, p, s)
        });
        // The caller of a Block decoder has read the header, which the decoder
        // does not take.
        let header_size = block.header_size as usize;
        test(
            "block",
            &data[header_size..],
            Box::new(|i, ip, n, o, op, s| {
                lzma_block_buffer_decode(&mut block, NO_ALLOC, i, ip, n, o, op, s)
            }),
        );
    }
}

fn uninit(size: usize) -> Vec<MaybeUninit<u8>> {
    vec![MaybeUninit::uninit(); size]
}

#[test]
fn encoders_reject_null_and_bad_positions() {
    with_encoders(|name, mut encode| {
        let mut buf = [0u8; 256];
        let (input, out) = (TEXT.as_ptr(), buf.as_mut_ptr());
        let mut pos = 3;
        assert_eq!(
            encode(ptr::null(), 1, out, &mut pos, 256),
            LZMA_PROG_ERROR,
            "{name}"
        );
        assert_eq!(
            encode(input, 8, ptr::null_mut(), &mut pos, 256),
            LZMA_PROG_ERROR,
            "{name}"
        );
        // Unlike the decoders, not even when there is no room anyway.
        assert_eq!(
            encode(input, 8, ptr::null_mut(), &mut pos, 3),
            LZMA_PROG_ERROR,
            "{name}"
        );
        assert_eq!(
            encode(input, 8, out, ptr::null_mut(), 256),
            LZMA_PROG_ERROR,
            "{name}"
        );
        assert_eq!(
            encode(input, 8, out, &mut pos, 2),
            LZMA_PROG_ERROR,
            "{name}"
        );
        assert_eq!(encode(input, 8, out, &mut pos, 3), LZMA_BUF_ERROR, "{name}");
        assert_eq!(pos, 3, "{name}");
        assert_eq!(buf, [0; 256], "{name}");
        assert_eq!(
            encode(ptr::null(), 0, buf.as_mut_ptr(), &mut pos, 256),
            LZMA_OK,
            "{name}"
        );
        assert!(pos > 3, "{name}");
    });
}

#[test]
fn easy_encode_answers_the_preset_first() {
    let mut pos = 0;
    let mut encode = |preset| unsafe {
        lzma_easy_buffer_encode(
            preset,
            LZMA_CHECK_CRC32,
            NO_ALLOC,
            ptr::null(),
            1,
            ptr::null_mut(),
            &mut pos,
            0,
        )
    };
    assert_eq!(encode(99), LZMA_OPTIONS_ERROR);
    assert_eq!(encode(1), LZMA_PROG_ERROR);
}

#[test]
fn decoders_reject_null_and_bad_positions() {
    with_decoders(|name, data, mut decode| {
        let mut out = [0u8; 64];
        let (input, size, out) = (data.as_ptr(), data.len(), out.as_mut_ptr());
        let (mut ip, mut op) = (0, 0);
        let null = ptr::null_mut();
        let results = [
            decode(ptr::null(), &mut ip, size, out, &mut op, 64),
            decode(input, null, size, out, &mut op, 64),
            decode(input, &mut ip, size, ptr::null_mut(), &mut op, 64),
            decode(input, &mut ip, size, out, null, 64),
            decode(input, &mut (size + 1), size, out, &mut op, 64),
            decode(input, &mut ip, size, out, &mut 65, 64),
        ];
        assert_eq!(results, [LZMA_PROG_ERROR; 6], "{name}");

        // With nothing left the pointer does not matter, except to raw_decode.
        let (mut ip, mut op) = (size, 64);
        let ret = [
            decode(ptr::null(), &mut ip, size, out, &mut 0, 64),
            decode(input, &mut 0, size, ptr::null_mut(), &mut op, 64),
        ];
        let expected = match name {
            "raw" => [LZMA_PROG_ERROR; 2],
            _ => [LZMA_DATA_ERROR, LZMA_BUF_ERROR],
        };
        assert_eq!(ret, expected, "{name}");
        assert_eq!((ip, op), (size, 64), "{name}");
    });
}

/// C rejects the flag before it reads `memlimit`.
#[test]
fn stream_decode_reads_memlimit_last() {
    let mut pos = [0, 0];
    let [ip, op] = &mut pos;
    let ret = unsafe {
        lzma_stream_buffer_decode(
            ptr::null_mut(),
            LZMA_TELL_ANY_CHECK,
            NO_ALLOC,
            TEXT.as_ptr(),
            ip,
            8,
            ptr::null_mut(),
            op,
            0,
        )
    };
    assert_eq!(ret, LZMA_PROG_ERROR);
}

#[test]
fn positions_count_from_the_start_of_the_buffers() {
    let mut encoded = Vec::new();
    with_encoders(|name, mut encode| {
        let mut runs = [0, 7].map(|start| {
            let mut out = uninit(300);
            let mut pos = start;
            let ret = encode(
                TEXT.as_ptr(),
                TEXT.len(),
                out.as_mut_ptr().cast(),
                &mut pos,
                300,
            );
            assert_eq!(ret, LZMA_OK, "{name}");
            let out = &out[start..pos];
            out.iter()
                .map(|b| unsafe { b.assume_init() })
                .collect::<Vec<u8>>()
        });
        assert_eq!(runs[0], runs[1], "{name}");
        encoded.push(mem::take(&mut runs[0]));
    });
    assert_eq!(
        encoded[0], encoded[1],
        "easy and stream use the same filters"
    );

    with_decoders(|name, data, mut decode| {
        let mut input = vec![0xff; 5];
        input.extend_from_slice(data);
        let mut out = uninit(7 + TEXT.len());
        let (mut ip, mut op) = (5, 7);
        let ret = decode(
            input.as_ptr(),
            &mut ip,
            input.len(),
            out.as_mut_ptr().cast(),
            &mut op,
            out.len(),
        );
        assert_eq!(ret, LZMA_OK, "{name}");
        assert_eq!((ip, op), (input.len(), out.len()), "{name}");
        for (byte, expected) in out[7..].iter().zip(TEXT) {
            assert_eq!(unsafe { byte.assume_init() }, *expected, "{name}");
        }

        // One byte short on either side: the positions stay.
        let (mut ip, mut op) = (5, 7);
        let ret = decode(
            input.as_ptr(),
            &mut ip,
            input.len(),
            out.as_mut_ptr().cast(),
            &mut op,
            out.len() - 1,
        );
        assert_eq!((ret, ip, op), (LZMA_BUF_ERROR, 5, 7), "{name}");
        let ret = decode(
            input.as_ptr(),
            &mut ip,
            input.len() - 1,
            out.as_mut_ptr().cast(),
            &mut op,
            out.len(),
        );
        // C restores the position before it asks whether the input ran out, but
        // only in the Stream decoder.
        let truncated = match name {
            "stream" => LZMA_BUF_ERROR,
            _ => LZMA_DATA_ERROR,
        };
        assert_eq!((ret, ip, op), (truncated, 5, 7), "{name}");
    });
}

/// C takes the two buffers as `restrict` pointers, so they may be one buffer as
/// long as no byte is both written and read.
#[test]
fn input_and_output_may_be_one_buffer() {
    with_encoders(|name, mut encode| {
        let mut separate = [0; 300];
        let mut end = 0;
        encode(
            TEXT.as_ptr(),
            TEXT.len(),
            separate.as_mut_ptr(),
            &mut end,
            300,
        );
        // Input before the output position, then behind the end of the output.
        for (in_start, out_start) in [(0, TEXT.len()), (400, 0)] {
            let mut buf = [0u8; 500];
            buf[in_start..][..TEXT.len()].copy_from_slice(TEXT);
            let buf = buf.as_mut_ptr();
            let mut pos = out_start;
            let ret = encode(buf.wrapping_add(in_start), TEXT.len(), buf, &mut pos, 500);
            assert_eq!((ret, pos), (LZMA_OK, out_start + end), "{name}");
            let out = unsafe { std::slice::from_raw_parts(buf.wrapping_add(out_start), end) };
            assert_eq!(out, &separate[..end], "{name}");
        }
    });
    with_decoders(|name, data, mut decode| {
        for (in_start, out_start) in [(0, data.len()), (400, 0)] {
            let mut buf = [0u8; 600];
            buf[in_start..][..data.len()].copy_from_slice(data);
            let buf = buf.as_mut_ptr();
            let (mut ip, mut op) = (in_start, out_start);
            let ret = decode(buf, &mut ip, in_start + data.len(), buf, &mut op, 600);
            assert_eq!(ret, LZMA_OK, "{name}");
            assert_eq!(
                (ip, op),
                (in_start + data.len(), out_start + TEXT.len()),
                "{name}"
            );
            let out =
                unsafe { std::slice::from_raw_parts(buf.wrapping_add(out_start), TEXT.len()) };
            assert_eq!(out, TEXT, "{name}");
        }
    });
}

/// More than one LZMA2 chunk, with sizes on both sides of the boundary.
#[test]
fn uncompressed_chunks_round_trip() {
    let mut options = preset();
    let mut chain = chain(&mut options);
    for size in [1, 0xffff, 0x10000, 0x10001, 0x20003] {
        let input: Vec<u8> = (0..size as u32)
            .map(|i| (i.wrapping_mul(0x9e37_79b9) >> 24) as u8)
            .collect();
        let mut block = block(chain.as_mut_ptr());
        let mut out = uninit(size + 100);
        let mut end = 0;
        let mut back = uninit(size);
        let mut op = 0;
        unsafe {
            assert_eq!(
                lzma_block_uncomp_encode(
                    &mut block,
                    input.as_ptr(),
                    size,
                    out.as_mut_ptr().cast(),
                    &mut end,
                    out.len(),
                ),
                LZMA_OK
            );
            assert_eq!(end, lzma_block_total_size(&block) as usize);
            let mut ip = block.header_size as usize;
            assert_eq!(
                lzma_block_buffer_decode(
                    &mut block,
                    NO_ALLOC,
                    out.as_ptr().cast(),
                    &mut ip,
                    end,
                    back.as_mut_ptr().cast(),
                    &mut op,
                    size,
                ),
                LZMA_OK
            );
            assert_eq!((ip, op), (end, size));
            assert!(back.iter().zip(&input).all(|(a, b)| a.assume_init() == *b));
        }
    }
}

#[test]
fn index_functions_answer_null_and_bad_positions() {
    unsafe {
        let index = lzma_index_init(NO_ALLOC);
        assert_eq!(lzma_index_append(index, NO_ALLOC, 100, 200), LZMA_OK);
        let size = lzma_index_size(index) as usize;

        let mut out = uninit(64);
        let out: *mut u8 = out.as_mut_ptr().cast();
        let mut op = 5;
        let null = ptr::null_mut();
        let results = [
            lzma_index_buffer_encode(ptr::null(), out, &mut op, 64),
            lzma_index_buffer_encode(index, ptr::null_mut(), &mut op, 64),
            lzma_index_buffer_encode(index, out, null, 64),
            lzma_index_buffer_encode(index, out, &mut op, 4),
        ];
        assert_eq!(results, [LZMA_PROG_ERROR; 4]);
        assert_eq!(
            lzma_index_buffer_encode(index, out, &mut op, 4 + size),
            LZMA_BUF_ERROR
        );
        assert_eq!(op, 5);
        assert_eq!(
            lzma_index_buffer_encode(index, out, &mut op, 5 + size),
            LZMA_OK
        );
        assert_eq!(op, 5 + size);

        let mut memlimit = u64::MAX;
        let mut decoded = ptr::null_mut();
        let mut decode = |memlimit, input, ip, in_size| {
            decoded = ptr::dangling_mut();
            let ret =
                lzma_index_buffer_decode(&mut decoded, memlimit, NO_ALLOC, input, ip, in_size);
            (ret, decoded)
        };
        let mut ip = 5;
        let rejected = (LZMA_PROG_ERROR, ptr::null_mut());
        assert_eq!(decode(ptr::null_mut(), out, &mut ip, op), rejected);
        assert_eq!(decode(&mut memlimit, ptr::null(), &mut ip, op), rejected);
        // NULL is rejected even with nothing left, unlike in the decoders above.
        assert_eq!(decode(&mut memlimit, ptr::null(), &mut 0, 0), rejected);
        assert_eq!(decode(&mut memlimit, out, null, op), rejected);
        assert_eq!(decode(&mut memlimit, out, &mut ip, 4), rejected);
        assert_eq!(
            decode(&mut memlimit, out, &mut ip, op - 1),
            (LZMA_DATA_ERROR, ptr::null_mut())
        );
        let mut low = 1;
        assert_eq!(decode(&mut low, out, &mut ip, op).0, LZMA_MEMLIMIT_ERROR);
        assert_eq!(low, lzma_index_memusage(1, 1));
        assert_eq!(ip, 5);
        let (ret, decoded) = decode(&mut memlimit, out, &mut ip, op);
        assert_eq!((ret, ip), (LZMA_OK, op));
        assert_eq!(lzma_index_uncompressed_size(decoded), 200);
        lzma_index_end(decoded, NO_ALLOC);

        // Without input, the other two pointers are not looked at.
        let mut ip = 8;
        assert_eq!(
            lzma_index_hash_decode(ptr::null_mut(), ptr::null(), &mut ip, 8),
            LZMA_BUF_ERROR
        );

        let hash = lzma_index_hash_init(ptr::null_mut(), NO_ALLOC);
        assert_eq!(lzma_index_hash_append(hash, 100, 200), LZMA_OK);
        let mut ip = 5;
        for end in [4, 5] {
            assert_eq!(
                lzma_index_hash_decode(hash, out, &mut ip, end),
                LZMA_BUF_ERROR
            );
        }
        assert_eq!(lzma_index_hash_decode(hash, out, &mut ip, 8), LZMA_OK);
        assert_eq!(ip, 8);
        assert_eq!(
            lzma_index_hash_decode(hash, out, &mut ip, op),
            LZMA_STREAM_END
        );
        assert_eq!(ip, op);
        lzma_index_hash_end(hash, NO_ALLOC);
        lzma_index_end(index, NO_ALLOC);
    }
}
