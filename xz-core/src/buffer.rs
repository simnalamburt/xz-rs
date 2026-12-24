//! The buffers of the single-call functions.
//!
//! liblzma lets the input and the output be parts of one buffer, as long as no byte
//! is read after it was written. `&[u8]` beside `&mut [u8]` cannot say that, so
//! these types keep the pointer of a slice, its length and its lifetime, and make no
//! reference to the bytes.
use core::marker::PhantomData;
use core::mem::MaybeUninit;
use core::ptr::NonNull;

/// The input of a decoder.
#[derive(Clone, Copy)]
pub struct InBuf<'a> {
    ptr: NonNull<u8>,
    len: usize,
    bytes: PhantomData<&'a [u8]>,
}

impl InBuf<'_> {
    /// # Safety
    /// For the lifetime, `ptr` must be readable for `len` bytes. The function it is
    /// passed to reads only what follows the position; what precedes it may be
    /// anything. An [`OutBuf`] may overlap it where nothing is read after it was
    /// written.
    #[inline(always)]
    pub const unsafe fn from_raw(ptr: NonNull<u8>, len: usize) -> Self {
        Self {
            ptr,
            len,
            bytes: PhantomData,
        }
    }
    #[inline(always)]
    pub(crate) const fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }
    #[inline(always)]
    pub const fn len(&self) -> usize {
        self.len
    }
}

impl<'a> From<&'a [u8]> for InBuf<'a> {
    #[inline(always)]
    fn from(bytes: &'a [u8]) -> Self {
        Self {
            ptr: NonNull::from(bytes).cast(),
            len: bytes.len(),
            bytes: PhantomData,
        }
    }
}

/// The output of a single-call function. It need not be initialised.
pub struct OutBuf<'a> {
    ptr: NonNull<u8>,
    len: usize,
    bytes: PhantomData<&'a mut [MaybeUninit<u8>]>,
}

impl OutBuf<'_> {
    /// # Safety
    /// For the lifetime, `ptr` must be writable for `len` bytes. The function it is
    /// passed to writes only what follows the position, and the input may lie in
    /// any part that it does not write.
    #[inline(always)]
    pub const unsafe fn from_raw(ptr: NonNull<u8>, len: usize) -> Self {
        Self {
            ptr,
            len,
            bytes: PhantomData,
        }
    }
    #[inline(always)]
    pub(crate) const fn as_non_null(&self) -> NonNull<u8> {
        self.ptr
    }
    #[inline(always)]
    pub(crate) const fn as_mut_ptr(&self) -> *mut u8 {
        self.ptr.as_ptr()
    }
    #[inline(always)]
    pub const fn len(&self) -> usize {
        self.len
    }
}

impl<'a> From<&'a mut [MaybeUninit<u8>]> for OutBuf<'a> {
    #[inline(always)]
    fn from(bytes: &'a mut [MaybeUninit<u8>]) -> Self {
        Self {
            len: bytes.len(),
            ptr: NonNull::from(bytes).cast(),
            bytes: PhantomData,
        }
    }
}

impl<'a> From<&'a mut [u8]> for OutBuf<'a> {
    /// Nothing uninitialised is ever written.
    #[inline(always)]
    fn from(bytes: &'a mut [u8]) -> Self {
        Self {
            len: bytes.len(),
            ptr: NonNull::from(bytes).cast(),
            bytes: PhantomData,
        }
    }
}
