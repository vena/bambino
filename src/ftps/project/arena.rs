//! # Where the members of a `.3mf` read are kept
//!
//! A [`ProjectStream`](super::ProjectStream) writes each kept member (`slice_info.config`, the two
//! bed-type configs, every image) one after another into one [`Arena`], and records only where
//! each landed. The arena is either a slice the caller owns ([`SliceArena`], so the caller sizes
//! the memory) or a `Vec` that grows to what the members need, up to a limit ([`VecArena`], for a
//! read with no caller buffer). One parser serves both.
//!
//! The inflater uses the output as its own history, so a member stays contiguous in the arena.

#[cfg(not(feature = "std"))]
use alloc::borrow::Cow;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;
#[cfg(feature = "std")]
use std::borrow::Cow;

/// How far a [`VecArena`] grows when a member's size isn't known up front.
pub(crate) const OUTPUT_GROW_STEP: usize = 4096;

/// The arena has no room for more.
pub(crate) struct OutputFull;

/// The memory a read writes its kept members into.
pub(crate) trait Arena<'b> {
    /// The most bytes this arena can ever hold.
    fn limit(&self) -> usize;
    /// Makes [`bytes_mut`](Self::bytes_mut) at least `end` bytes long, or says it can't.
    ///
    /// A growing arena may grow past `end`, but not past `ceiling` (`end <= ceiling`).
    fn ensure(&mut self, end: usize, ceiling: usize) -> Result<(), OutputFull>;
    /// The memory members are written into.
    fn bytes_mut(&mut self) -> &mut [u8];
    /// The first `used` bytes, borrowed from the caller's slice or owned.
    fn into_bytes(self, used: usize) -> Cow<'b, [u8]>;
}

/// An arena that is a slice the caller owns.
pub(crate) struct SliceArena<'b>(&'b mut [u8]);

impl<'b> SliceArena<'b> {
    /// Wraps `buf`; members that don't fit it are refused.
    pub(crate) fn new(buf: &'b mut [u8]) -> Self {
        Self(buf)
    }
}

impl<'b> Arena<'b> for SliceArena<'b> {
    fn limit(&self) -> usize {
        self.0.len()
    }

    fn ensure(&mut self, end: usize, _ceiling: usize) -> Result<(), OutputFull> {
        if end <= self.0.len() {
            Ok(())
        } else {
            Err(OutputFull)
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.0
    }

    fn into_bytes(self, used: usize) -> Cow<'b, [u8]> {
        let buf: &'b [u8] = self.0;
        Cow::Borrowed(&buf[..used])
    }
}

/// An arena that grows to what the members need, up to a limit.
pub(crate) struct VecArena {
    vec: Vec<u8>,
    limit: usize,
}

impl VecArena {
    /// An empty arena that refuses to hold more than `limit` bytes.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            vec: Vec::new(),
            limit,
        }
    }

    /// An empty arena with no limit but each member's own cap.
    #[cfg(test)]
    pub(crate) fn unbounded() -> Self {
        Self::new(usize::MAX)
    }
}

impl Arena<'static> for VecArena {
    fn limit(&self) -> usize {
        self.limit
    }

    fn ensure(&mut self, end: usize, ceiling: usize) -> Result<(), OutputFull> {
        if end > self.limit {
            return Err(OutputFull);
        }
        if self.vec.len() < end {
            let len = end
                .max(self.vec.len().saturating_add(OUTPUT_GROW_STEP))
                .min(ceiling.min(self.limit));
            self.vec.reserve_exact(len - self.vec.len());
            self.vec.resize(len, 0);
        }
        Ok(())
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.vec
    }

    fn into_bytes(mut self, used: usize) -> Cow<'static, [u8]> {
        self.vec.truncate(used);
        Cow::Owned(self.vec)
    }
}
