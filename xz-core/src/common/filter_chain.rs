use crate::types::{LZMA_VLI_UNKNOWN, lzma_filter, lzma_filter_info};
use core::marker::PhantomData;
use core::ptr::NonNull;

/// A filter chain in C's form: the filters, then an entry whose `id` is
/// `LZMA_VLI_UNKNOWN`. A slice would need its length counted first; this is one
/// pointer, and the filters are borrowed one after the other up to that entry.
///
/// `lzma_filter::options` keeps C's contract: NULL, or the options struct that `id`
/// names.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct FilterChain<'a> {
    first: NonNull<lzma_filter>,
    filters: PhantomData<&'a [lzma_filter]>,
}

impl<'a> FilterChain<'a> {
    /// A chain without filters.
    pub const EMPTY: Self = {
        const END: &lzma_filter = &lzma_filter {
            id: LZMA_VLI_UNKNOWN,
            options: core::ptr::null_mut(),
        };
        // SAFETY: a reference is not NULL, and the entry ends the chain.
        unsafe { Self::from_ptr(NonNull::new_unchecked(core::ptr::from_ref(END).cast_mut())) }
    };
    /// The chain that `filters` holds, or `None` if no entry ends it.
    pub fn new(filters: &'a [lzma_filter]) -> Option<Self> {
        filters
            .iter()
            .any(|filter| filter.id == LZMA_VLI_UNKNOWN)
            .then_some(Self {
                first: NonNull::from(filters).cast(),
                filters: PhantomData,
            })
    }
    /// # Safety
    /// For the lifetime, `first` must be readable up to an entry whose `id` is
    /// `LZMA_VLI_UNKNOWN`, that one included.
    #[inline(always)]
    pub const unsafe fn from_ptr(first: NonNull<lzma_filter>) -> Self {
        Self {
            first,
            filters: PhantomData,
        }
    }
    /// The filters of a C struct, which may be NULL.
    ///
    /// # Safety
    /// As [`Self::from_ptr`], or NULL.
    #[inline(always)]
    pub(crate) unsafe fn from_nullable(first: *const lzma_filter) -> Option<Self> {
        NonNull::new(first.cast_mut()).map(|first| Self::from_ptr(first))
    }
    /// The first entry: a filter, or the entry that ends the chain.
    #[inline(always)]
    pub(crate) const fn first(self) -> &'a lzma_filter {
        // SAFETY: see from_ptr.
        unsafe { self.first.as_ref() }
    }
    /// What follows the first filter.
    ///
    /// # Safety
    /// The chain must not be empty.
    #[inline(always)]
    pub(crate) const unsafe fn rest(self) -> Self {
        Self::from_ptr(self.first.add(1))
    }
    #[inline(always)]
    pub(crate) const fn as_ptr(self) -> *const lzma_filter {
        self.first.as_ptr()
    }
    #[inline(always)]
    pub const fn iter(self) -> Filters<'a> {
        Filters(self)
    }
}

/// The filters of a [`FilterChain`].
pub struct Filters<'a>(FilterChain<'a>);

impl<'a> Iterator for Filters<'a> {
    type Item = &'a lzma_filter;
    #[inline(always)]
    fn next(&mut self) -> Option<Self::Item> {
        // SAFETY: the chain is readable up to the entry this stops at. C callers may
        // leave the options of that entry uninitialised, so it gets no reference.
        unsafe {
            if (*self.0.as_ptr()).id == LZMA_VLI_UNKNOWN {
                return None;
            }
            let filter = self.0.first();
            self.0 = self.0.rest();
            Some(filter)
        }
    }
}

/// The coders that a [`FilterChain`] resolves to, in the order they call each other.
/// An entry whose `init` is `None` ends it.
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct CoderChain<'a> {
    first: NonNull<lzma_filter_info>,
    coders: PhantomData<&'a [lzma_filter_info]>,
}

impl<'a> CoderChain<'a> {
    /// # Safety
    /// For the lifetime, `first` must be readable up to the entry that ends the
    /// chain, that one included.
    #[inline(always)]
    pub(crate) const unsafe fn from_ptr(first: NonNull<lzma_filter_info>) -> Self {
        Self {
            first,
            coders: PhantomData,
        }
    }
    /// The first entry: a coder, or the entry that ends the chain.
    #[inline(always)]
    pub(crate) const fn first(self) -> &'a lzma_filter_info {
        // SAFETY: see from_ptr.
        unsafe { self.first.as_ref() }
    }
    /// What follows the first coder.
    ///
    /// # Safety
    /// The chain must not be empty.
    #[inline(always)]
    pub(crate) const unsafe fn rest(self) -> Self {
        Self::from_ptr(self.first.add(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn filter(id: u64) -> lzma_filter {
        lzma_filter {
            id,
            options: core::ptr::null_mut(),
        }
    }

    #[test]
    fn new_wants_an_entry_that_ends_the_chain() {
        assert!(FilterChain::new(&[]).is_none());
        assert!(FilterChain::new(&[filter(3), filter(4)]).is_none());
        let filters = [filter(3), filter(4), filter(LZMA_VLI_UNKNOWN), filter(5)];
        let chain = FilterChain::new(&filters).unwrap();
        assert!(chain.iter().map(|filter| filter.id).eq([3, 4]));
    }

    #[test]
    fn empty_has_no_filters() {
        assert!(FilterChain::EMPTY.iter().next().is_none());
    }
}
