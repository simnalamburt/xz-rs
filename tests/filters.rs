//! The options of a filter chain are freed with it.

#![cfg(all(feature = "xz-core", not(target_family = "wasm")))]

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use xz::stream::{Filters, LzmaOptions, Stream};

struct Counting;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        LIVE.set(LIVE.get() + 1);
        unsafe { System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE.set(LIVE.get() - 1);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

#[test]
fn options_are_freed() {
    let before = LIVE.get();
    {
        let mut filters = Filters::new();
        filters.delta_properties(&[3]).unwrap();
        filters.x86_properties(&[0, 16, 0, 0]).unwrap();
        filters.x86();
        filters.lzma2_properties(&[8]).unwrap();
        assert!(filters.lzma2_properties(&[255]).is_err());
        drop(Stream::new_raw_decoder(&filters).unwrap());

        let mut filters = Filters::new();
        filters.arm64().lzma2(&LzmaOptions::new_preset(1).unwrap());
        drop(Stream::new_raw_encoder(&filters).unwrap());
    }
    assert_eq!(LIVE.get(), before);
}
