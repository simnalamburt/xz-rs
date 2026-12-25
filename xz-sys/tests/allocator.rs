//! Custom allocators: what they are called for and what C lets them do.

#![cfg(not(target_family = "wasm"))]

use std::os::raw::c_void;
use std::ptr;

use xz_sys::*;

struct Counter {
    allocator: lzma_allocator,
    live: isize,
    calls: usize,
    fail_at: usize,
    moves: bool,
}

unsafe extern "C" fn alloc(opaque: *mut c_void, nmemb: usize, size: usize) -> *mut c_void {
    let counter: *mut Counter = opaque.cast();
    unsafe {
        (*counter).calls += 1;
        if (*counter).calls == (*counter).fail_at {
            return ptr::null_mut();
        }
        if (*counter).moves {
            // C reads the struct afresh for every call, so a callback may write to it.
            (*counter).allocator.alloc = Some(alloc);
            (*counter).allocator.opaque = opaque;
        }
        (*counter).live += 1;
        lzma_alloc(nmemb * size, ptr::null())
    }
}

unsafe extern "C" fn free(opaque: *mut c_void, ptr: *mut c_void) {
    let counter: *mut Counter = opaque.cast();
    unsafe {
        (*counter).live -= isize::from(!ptr.is_null());
        lzma_free(ptr, ptr::null());
    }
}

/// Runs `test` with an allocator that fails at the given call, 0 for never.
fn with(
    (has_alloc, has_free): (bool, bool),
    fail_at: usize,
    test: impl FnOnce(*const lzma_allocator),
) -> (isize, usize) {
    let counter = Box::into_raw(Box::new(Counter {
        allocator: lzma_allocator {
            alloc: None,
            free: None,
            opaque: ptr::null_mut(),
        },
        live: 0,
        calls: 0,
        fail_at,
        moves: true,
    }));
    unsafe {
        (*counter).allocator = lzma_allocator {
            alloc: has_alloc.then_some(alloc),
            free: has_free.then_some(free),
            opaque: counter.cast(),
        };
        test(&raw const (*counter).allocator);
        let counter = Box::from_raw(counter);
        (counter.live, counter.calls)
    }
}

const INPUT: &[u8] = b"some input, some more input, and some input again";

unsafe fn round_trip(allocator: *const lzma_allocator) -> lzma_ret {
    let mut out = [0; 256];
    let mut out_pos = 0;
    unsafe {
        let ret = lzma_easy_buffer_encode(
            0,
            LZMA_CHECK_CRC32,
            allocator,
            INPUT.as_ptr(),
            INPUT.len(),
            out.as_mut_ptr(),
            &mut out_pos,
            out.len(),
        );
        if ret != LZMA_OK {
            return ret;
        }
        let mut decoded = [0; 64];
        let (mut memlimit, mut in_pos, mut decoded_pos) = (u64::MAX, 0, 0);
        let ret = lzma_stream_buffer_decode(
            &mut memlimit,
            0,
            allocator,
            out.as_ptr(),
            &mut in_pos,
            out_pos,
            decoded.as_mut_ptr(),
            &mut decoded_pos,
            decoded.len(),
        );
        if ret == LZMA_OK {
            assert_eq!(&decoded[..decoded_pos], INPUT);
        }
        ret
    }
}

#[test]
fn either_function_may_be_missing() {
    for functions in [(true, true), (true, false), (false, true), (false, false)] {
        let (live, calls) = with(functions, 0, |allocator| unsafe {
            assert_eq!(round_trip(allocator), LZMA_OK);
        });
        assert_eq!(calls > 0, functions.0);
        // Only one of the two is counted if the other is missing.
        assert_eq!(
            live.signum(),
            isize::from(functions.0) - isize::from(functions.1)
        );
    }
}

#[test]
fn a_failed_allocation_leaks_nothing() {
    let (_, calls) = with((true, true), 0, |allocator| unsafe {
        round_trip(allocator);
    });
    for fail_at in 1..=calls {
        let (live, _) = with((true, true), fail_at, |allocator| unsafe {
            assert_eq!(round_trip(allocator), LZMA_MEM_ERROR);
        });
        assert_eq!(live, 0);
    }
}

#[test]
fn a_stream_keeps_its_allocator() {
    let (live, calls) = with((true, true), 0, |allocator| unsafe {
        let mut strm: lzma_stream = std::mem::zeroed();
        strm.allocator = allocator;
        assert_eq!(lzma_easy_encoder(&mut strm, 0, LZMA_CHECK_CRC32), LZMA_OK);
        let mut out = [0; 256];
        strm.next_in = INPUT.as_ptr();
        strm.avail_in = INPUT.len();
        strm.next_out = out.as_mut_ptr();
        strm.avail_out = out.len();
        assert_eq!(lzma_code(&mut strm, LZMA_FINISH), LZMA_STREAM_END);
        assert_eq!(strm.allocator, allocator);
        lzma_end(&mut strm);
    });
    assert_eq!(live, 0);
    assert!(calls > 0);
}

#[test]
fn strings_and_indexes_use_the_allocator() {
    let (live, calls) = with((true, true), 0, |allocator| unsafe {
        let mut filters: [lzma_filter; 5] = std::mem::zeroed();
        let filters = filters.as_mut_ptr();
        assert!(
            lzma_str_to_filters(
                c"x86 lzma2".as_ptr(),
                ptr::null_mut(),
                filters,
                0,
                allocator
            )
            .is_null()
        );
        let mut string = ptr::null_mut();
        assert_eq!(
            lzma_str_from_filters(&mut string, filters, 0, allocator),
            LZMA_OK
        );
        lzma_free(string.cast(), allocator);
        lzma_filters_free(filters, allocator);

        let index = lzma_index_init(allocator);
        assert_eq!(lzma_index_append(index, allocator, 100, 200), LZMA_OK);
        let copy = lzma_index_dup(index, allocator);
        lzma_index_end(index, allocator);
        lzma_index_end(copy, allocator);
    });
    assert_eq!(live, 0);
    assert!(calls >= 5);
}
