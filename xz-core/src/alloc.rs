#[cfg(feature = "custom_allocator")]
mod c;
#[cfg(feature = "custom_allocator")]
mod custom;
#[cfg(feature = "custom_allocator")]
mod rust;

#[cfg(not(feature = "custom_allocator"))]
use crate::raw_alloc as policy;
#[cfg(feature = "custom_allocator")]
use custom as policy;

#[cfg(feature = "custom_allocator")]
pub use c::{c_allocator, c_allocator_ptr, lzma_c_alloc, lzma_c_free};
#[cfg(feature = "custom_allocator")]
pub use rust::rust_allocator;

#[cfg(feature = "custom_allocator")]
pub use policy::{lzma_alloc, lzma_alloc_zero, lzma_free};

use crate::types::lzma_allocator;
use core::marker::PhantomData;
#[cfg(feature = "custom_allocator")]
use core::ptr::NonNull;

/// Where a function gets its memory from.
///
/// Without the feature `custom_allocator` that is always the global allocator, and this
/// takes no space. With it, this is one pointer to the struct of a C caller. No
/// reference is made to that struct: its functions may change it while they are called.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct Allocator<'a> {
    #[cfg(feature = "custom_allocator")]
    c: Option<NonNull<lzma_allocator>>,
    lifetime: PhantomData<&'a lzma_allocator>,
}

impl<'a> Allocator<'a> {
    /// The global allocator of Rust.
    pub const GLOBAL: Self = Self {
        #[cfg(feature = "custom_allocator")]
        c: None,
        lifetime: PhantomData,
    };
    /// # Safety
    /// For the lifetime, `allocator` must be readable. Its functions, where it has them,
    /// must behave like `malloc` and `free`; those of C stand in for the others.
    #[cfg(feature = "custom_allocator")]
    #[inline(always)]
    pub const unsafe fn from_ptr(allocator: NonNull<lzma_allocator>) -> Self {
        Self {
            c: Some(allocator),
            lifetime: PhantomData,
        }
    }
    /// The allocator that C passes, where NULL stands for `malloc` and `free`.
    ///
    /// # Safety
    /// As [`Self::from_ptr`], or NULL.
    #[cfg(feature = "custom_allocator")]
    #[inline(always)]
    pub unsafe fn from_c(allocator: *const lzma_allocator) -> Self {
        let allocator = if allocator.is_null() {
            c_allocator_ptr()
        } else {
            allocator
        };
        Self {
            c: NonNull::new(allocator.cast_mut()),
            lifetime: PhantomData,
        }
    }
    /// The allocator of a stream, where NULL stands for the global one.
    #[cfg(feature = "custom_allocator")]
    #[inline(always)]
    pub(crate) fn from_stream(allocator: *const lzma_allocator) -> Self {
        Self {
            c: NonNull::new(allocator.cast_mut()),
            lifetime: PhantomData,
        }
    }
    /// For a coder that keeps it.
    ///
    /// # Safety
    /// The allocator must outlive what is allocated from it.
    #[inline(always)]
    pub(crate) const unsafe fn keep(self) -> Allocator<'static> {
        Allocator {
            #[cfg(feature = "custom_allocator")]
            c: self.c,
            lifetime: PhantomData,
        }
    }
    #[cfg(feature = "custom_allocator")]
    #[inline(always)]
    fn as_ptr(self) -> *const lzma_allocator {
        self.c
            .map_or(core::ptr::null(), |c| c.as_ptr().cast_const())
    }
}

pub(crate) use policy::{
    internal_alloc_array, internal_alloc_bytes, internal_alloc_object,
    internal_alloc_untyped_bytes, internal_alloc_zeroed_array, internal_alloc_zeroed_bytes,
    internal_free, internal_free_array, internal_free_bytes, internal_free_dyn,
    internal_free_untyped_bytes,
};
