//! An allocator whose calls fail when a test says so.
use std::alloc::{Layout, alloc, dealloc};
use std::ffi::c_void;
use std::ptr;
use std::sync::atomic::{AtomicUsize, Ordering};

use xz_sys::lzma_allocator;

/// Allocates `left` more times, then answers NULL.
pub struct Limited {
    pub left: AtomicUsize,
}

impl Limited {
    pub fn new() -> Self {
        Self {
            left: AtomicUsize::new(usize::MAX),
        }
    }
    pub fn set(&self, left: usize) {
        self.left.store(left, Ordering::Relaxed);
    }
    /// `self` must outlive every use of the result.
    pub fn allocator(&self) -> lzma_allocator {
        lzma_allocator {
            alloc: Some(limited_alloc),
            free: Some(limited_free),
            opaque: ptr::from_ref(self).cast_mut().cast(),
        }
    }
}

const HEADER: usize = 16;

unsafe extern "C" fn limited_alloc(opaque: *mut c_void, nmemb: usize, size: usize) -> *mut c_void {
    let limited = unsafe { &*opaque.cast::<Limited>() };
    if limited
        .left
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
        .is_err()
    {
        return ptr::null_mut();
    }
    let size = nmemb * size + HEADER;
    unsafe {
        let base = alloc(Layout::from_size_align(size, HEADER).unwrap());
        base.cast::<usize>().write(size);
        base.add(HEADER).cast()
    }
}

unsafe extern "C" fn limited_free(_opaque: *mut c_void, ptr: *mut c_void) {
    if ptr.is_null() {
        return;
    }
    unsafe {
        let base = ptr.cast::<u8>().sub(HEADER);
        let size = base.cast::<usize>().read();
        dealloc(base, Layout::from_size_align(size, HEADER).unwrap());
    }
}
