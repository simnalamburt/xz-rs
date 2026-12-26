//! An allocator whose calls fail when a test says so.
use std::alloc::{Layout, alloc, dealloc};
use std::ffi::c_void;
use std::ptr;
use std::sync::Mutex;

use xz_sys::lzma_allocator;

/// Allocates `left` more times, then answers NULL.
pub struct Limited {
    left: Mutex<usize>,
}

impl Limited {
    pub fn new() -> Self {
        Self {
            left: Mutex::new(usize::MAX),
        }
    }
    pub fn set(&self, left: usize) {
        *self.left.lock().unwrap() = left;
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
    {
        let mut left = limited.left.lock().unwrap();
        if *left == 0 {
            return ptr::null_mut();
        }
        *left -= 1;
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
