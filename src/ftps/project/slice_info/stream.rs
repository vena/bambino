//! # Reading `Metadata/slice_info.config` from a `.3mf` as it downloads
//!
//! A printer without the file tunnel (P1 and A1) can't serve one archive member, and FTPS has no
//! `REST`, so the only way to its `slice_info.config` is to read the file from the front. The
//! slicers write that member after the G-code, near the end of a file that can be tens of MB, so
//! [`SliceInfoStream`] takes the download chunk by chunk and never holds the file: it parses ZIP
//! **local** file headers as they pass (the central directory sits after the member and isn't
//! needed), skips every member's data, and inflates `slice_info.config` alone, with
//! `miniz_oxide`'s non-wrapping core, into the output the caller supplies ([`MemberOutput`]).
//!
//! Peak memory is the caller's chunk, the parser's fixed state (a header, 64 bytes of extra field,
//! a 28-byte scan window and a descriptor), the inflater, and the member's inflated bytes.
//!
//! **Skipping a member.** Both slicers set general-purpose flag bit 3 on every entry
//! (`reference/02_ftps.md` [REF-FTPS-3MF-FRONT]), so a local header carries
//! no sizes and a member's length can't be read off it. The stream finds the end the way
//! `walk_front` does for a deflated entry: the data descriptor after it states a compressed size
//! equal to the bytes passed, and a ZIP header follows. Here that is a sliding scan over a
//! 28-byte window, for stored and deflated entries alike, so no PNG chunk walk and no inflating
//! of a skipped member. An entry without bit 3 is skipped by the size in its header, which is
//! read from the Zip64 extra field when the 32-bit field is `0xFFFFFFFF`.
//!
//! **Zip64 limits:** the Zip64 extra field is found only within the first 64 bytes of a header's
//! extra data.

#[cfg(not(feature = "std"))]
use alloc::boxed::Box;
#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use miniz_oxide::inflate::TINFLStatus;
use miniz_oxide::inflate::core::{DecompressorOxide, decompress, inflate_flags};

use super::{SLICE_INFO_MEMBER, ZIP_EOCD_SIG, member_violation};
use crate::error::Error;
use crate::ftps::project::{
    ZIP_CENTRAL_HEADER_SIG, ZIP_DESCRIPTOR_SIG, ZIP_FLAG_DATA_DESCRIPTOR, ZIP_FLAG_ENCRYPTED,
    ZIP_LOCAL_HEADER_LEN, ZIP_LOCAL_HEADER_SIG, ZIP_METHOD_DEFLATE, ZIP_METHOD_STORED,
    ZIP64_EXTRA_ID, ZIP64_SIZE_MARKER, crc32, find_extra, le_u16, le_u32, le_u64, violation,
};

/// How much of a local header's extra field is kept, to find the Zip64 record in.
const EXTRA_KEEP: usize = 64;
/// Longest data descriptor: signature, CRC-32, and two 8-byte Zip64 sizes.
const DESCRIPTOR_MAX: usize = 24;
/// Bytes a scan holds back so a descriptor and the header after it are seen whole.
///
/// The longest descriptor with its signature (24) plus the next header's signature (4), less the
/// one byte a candidate needs to exist.
const SCAN_HOLD: usize = DESCRIPTOR_MAX + 4;
/// How far a [`CappedVec`] grows when the member's size isn't known up front.
const OUTPUT_GROW_STEP: usize = 4096;

/// The output has no room for more of the member.
pub(crate) struct OutputFull;

/// Where [`SliceInfoStream`] puts the inflated member.
///
/// The inflater uses the output as its own history, so the member must stay contiguous in it.
pub(crate) trait MemberOutput {
    /// The most bytes this output can ever hold.
    fn capacity(&self) -> usize;
    /// Prepares for a member that declares it inflates to exactly `len` bytes.
    fn expect_len(&mut self, len: usize);
    /// Makes [`bytes_mut`](Self::bytes_mut) at least `end` bytes long, or says it can't.
    fn room(&mut self, end: usize) -> Result<(), OutputFull>;
    /// The buffer the member is written into.
    fn bytes_mut(&mut self) -> &mut [u8];
}

/// An output that is a slice the caller owns.
pub(crate) struct FixedOutput<'b>(&'b mut [u8]);

impl<'b> FixedOutput<'b> {
    /// Wraps `buf`; a member that inflates to more than `buf.len()` is refused.
    pub(crate) fn new(buf: &'b mut [u8]) -> Self {
        Self(buf)
    }
}

impl MemberOutput for FixedOutput<'_> {
    fn capacity(&self) -> usize {
        self.0.len()
    }

    fn expect_len(&mut self, _len: usize) {}

    fn room(&mut self, end: usize) -> Result<(), OutputFull> {
        if end <= self.0.len() {
            Ok(())
        } else {
            Err(OutputFull)
        }
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        self.0
    }
}

/// An output that grows to the member's real size, up to a cap.
pub(crate) struct CappedVec {
    vec: Vec<u8>,
    cap: usize,
}

impl CappedVec {
    /// An empty output that refuses a member larger than `cap` bytes.
    pub(crate) fn new(cap: usize) -> Self {
        Self {
            vec: Vec::new(),
            cap,
        }
    }

    /// Gives the buffer back, whose length is at least what was written.
    pub(crate) fn into_vec(self) -> Vec<u8> {
        self.vec
    }
}

impl MemberOutput for CappedVec {
    fn capacity(&self) -> usize {
        self.cap
    }

    fn expect_len(&mut self, len: usize) {
        if self.vec.len() < len {
            self.vec.reserve_exact(len - self.vec.len());
            self.vec.resize(len, 0);
        }
    }

    fn room(&mut self, end: usize) -> Result<(), OutputFull> {
        if end > self.cap {
            return Err(OutputFull);
        }
        if self.vec.len() < end {
            let len = end.max(self.vec.len() + OUTPUT_GROW_STEP).min(self.cap);
            self.vec.reserve_exact(len - self.vec.len());
            self.vec.resize(len, 0);
        }
        Ok(())
    }

    fn bytes_mut(&mut self) -> &mut [u8] {
        &mut self.vec
    }
}

/// What a chunk did to the stream.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flow {
    /// The member isn't complete; feed the next chunk.
    More,
    /// The member is complete and checked; the rest of the file isn't needed.
    Done,
}

/// Parts of the local header being read, and the member it describes.
#[derive(Default)]
struct Entry {
    flags: u16,
    method: u16,
    crc: u32,
    compressed_size: u64,
    uncompressed_size: u64,
    descriptor: bool,
    zip64: bool,
    target: bool,
    extra_len: usize,
}

/// Where the parser is in the archive.
#[derive(Clone, Copy)]
enum State {
    /// Collecting the fixed 30 bytes of a local header; `have` are in.
    Fixed { have: usize },
    /// Reading the name, comparing it with the target as it passes.
    Name { left: usize, at: usize },
    /// Reading the extra field.
    Extra { left: usize },
    /// Skipping data whose length the header gave.
    Skip { left: u64 },
    /// Copying a stored target whose length the header gave.
    Stored { left: u64 },
    /// Looking for the data descriptor that ends an entry with bit 3 set.
    Scan,
    /// Inflating the target.
    Inflate,
    /// Reading the data descriptor after an inflated target.
    Descriptor { have: usize },
    /// The target is complete and checked.
    Done,
    /// The central directory came first: the archive has no such member.
    Absent,
}

/// The scan's held-back bytes and how much data came before them.
struct Scan {
    held: [u8; SCAN_HOLD],
    held_len: usize,
    before: u64,
}

/// Reads `Metadata/slice_info.config` out of a `.3mf` fed to it in chunks, keeping only that member.
///
/// Feed every chunk to [`feed`](Self::feed) (or [`sink`](Self::sink) for a download's callback)
/// until it says [`Flow::Done`]; if the transfer ends first, call [`finish`](Self::finish) for
/// the verdict.
pub(crate) struct SliceInfoStream<O> {
    out: O,
    out_pos: usize,
    out_crc: u32,
    state: State,
    hdr: [u8; ZIP_LOCAL_HEADER_LEN],
    extra: [u8; EXTRA_KEEP],
    extra_kept: usize,
    entry: Entry,
    inflater: Option<Box<DecompressorOxide>>,
    in_total: u64,
    scan: Scan,
    desc: [u8; DESCRIPTOR_MAX],
}

impl<O: MemberOutput> SliceInfoStream<O> {
    /// A stream that writes the member into `out`.
    pub(crate) fn new(out: O) -> Self {
        Self {
            out,
            out_pos: 0,
            out_crc: 0,
            state: State::Fixed { have: 0 },
            hdr: [0; ZIP_LOCAL_HEADER_LEN],
            extra: [0; EXTRA_KEEP],
            extra_kept: 0,
            entry: Entry::default(),
            inflater: None,
            in_total: 0,
            scan: Scan {
                held: [0; SCAN_HOLD],
                held_len: 0,
                before: 0,
            },
            desc: [0; DESCRIPTOR_MAX],
        }
    }

    /// Whether the member has been read whole and checked.
    pub(crate) fn is_complete(&self) -> bool {
        matches!(self.state, State::Done)
    }

    /// Ends the stream after a transfer that ran to its end, giving the output and the member's length.
    ///
    /// # Errors
    ///
    /// - [`Error::InvalidArgument`] when the archive reached its central directory without the
    ///   member.
    /// - [`Error::ProtocolViolation`] when the bytes stopped inside an entry.
    pub(crate) fn finish(self) -> Result<(O, usize), Error> {
        match self.state {
            State::Done => Ok((self.out, self.out_pos)),
            State::Absent => Err(Error::InvalidArgument(
                format!("the .3mf has no {SLICE_INFO_MEMBER}: not a sliced file").into(),
            )),
            _ => Err(violation(
                "the .3mf ended before its central directory: truncated or not a ZIP archive",
            )),
        }
    }

    /// [`feed`](Self::feed) as a download sink: [`Flow::Done`] becomes an error that stops the transfer.
    ///
    /// The caller tells that error from a failure with [`is_complete`](Self::is_complete).
    pub(crate) fn sink(&mut self, chunk: &[u8]) -> Result<(), Error> {
        match self.feed(chunk)? {
            Flow::More => Ok(()),
            Flow::Done => Err(Error::InvalidArgument(
                "slice_info.config read: stop the transfer".into(),
            )),
        }
    }

    /// Takes the next bytes of the file.
    ///
    /// # Errors
    ///
    /// [`Error::ProtocolViolation`] for an archive this reader can't follow or a member that
    /// fails its size or CRC-32, and [`Error::InvalidArgument`] when the member inflates to more
    /// than the output holds.
    pub(crate) fn feed(&mut self, mut data: &[u8]) -> Result<Flow, Error> {
        loop {
            self.settle()?;
            if data.is_empty() || matches!(self.state, State::Done | State::Absent) {
                break;
            }
            match self.state {
                State::Fixed { have } => {
                    let take = (ZIP_LOCAL_HEADER_LEN - have).min(data.len());
                    self.hdr[have..have + take].copy_from_slice(&data[..take]);
                    data = &data[take..];
                    let have = have + take;
                    self.state = State::Fixed { have };
                    if have >= 4 {
                        self.check_signature()?;
                    }
                }
                State::Name { left, at } => {
                    let take = left.min(data.len());
                    if self.entry.target {
                        let member = SLICE_INFO_MEMBER.as_bytes();
                        for (i, byte) in data[..take].iter().enumerate() {
                            // `target` stays set only while the name is as long as the member's.
                            if !byte.eq_ignore_ascii_case(&member[at + i]) {
                                self.entry.target = false;
                                break;
                            }
                        }
                    }
                    data = &data[take..];
                    self.state = State::Name {
                        left: left - take,
                        at: at + take,
                    };
                }
                State::Extra { left } => {
                    let take = left.min(data.len());
                    let keep = take.min(EXTRA_KEEP - self.extra_kept);
                    self.extra[self.extra_kept..self.extra_kept + keep]
                        .copy_from_slice(&data[..keep]);
                    self.extra_kept += keep;
                    data = &data[take..];
                    self.state = State::Extra { left: left - take };
                }
                State::Skip { left } => {
                    let take = usize::try_from(left).map_or(data.len(), |l| l.min(data.len()));
                    data = &data[take..];
                    self.state = State::Skip {
                        left: left - take as u64,
                    };
                }
                State::Stored { left } => {
                    let take = usize::try_from(left).map_or(data.len(), |l| l.min(data.len()));
                    self.append_output(&data[..take])?;
                    data = &data[take..];
                    self.state = State::Stored {
                        left: left - take as u64,
                    };
                }
                State::Scan => data = self.scan(data)?,
                State::Inflate => {
                    let (used, done) = self.inflate(data)?;
                    data = &data[used..];
                    if done {
                        self.inflate_done()?;
                    }
                }
                State::Descriptor { have } => {
                    let take = (DESCRIPTOR_MAX - have).min(data.len());
                    self.desc[have..have + take].copy_from_slice(&data[..take]);
                    data = &data[take..];
                    self.state = State::Descriptor { have: have + take };
                    self.check_descriptor()?;
                }
                State::Done | State::Absent => break,
            }
        }
        Ok(if self.is_complete() {
            Flow::Done
        } else {
            Flow::More
        })
    }

    /// Takes the transitions that consume no bytes: a header that is whole, an empty name or extra field, an entry that is over.
    fn settle(&mut self) -> Result<(), Error> {
        loop {
            match self.state {
                State::Fixed { have } if have == ZIP_LOCAL_HEADER_LEN => self.parse_fixed(),
                State::Name { left: 0, .. } => {
                    self.state = State::Extra {
                        left: self.entry.extra_len,
                    };
                }
                State::Extra { left: 0 } => self.begin_entry()?,
                State::Skip { left: 0 } => self.state = State::Fixed { have: 0 },
                State::Stored { left: 0 } => self.stored_done()?,
                _ => return Ok(()),
            }
        }
    }

    /// Checks the four bytes that open an entry: a local header, or the end of the entries.
    fn check_signature(&mut self) -> Result<(), Error> {
        let sig = &self.hdr[..4];
        if sig == ZIP_LOCAL_HEADER_SIG {
            Ok(())
        } else if sig == ZIP_CENTRAL_HEADER_SIG || sig == ZIP_EOCD_SIG {
            self.state = State::Absent;
            Ok(())
        } else {
            Err(violation(
                "no ZIP local header where an entry is due: not a .3mf archive",
            ))
        }
    }

    /// Reads the fixed part of a local header.
    fn parse_fixed(&mut self) {
        let h = &self.hdr;
        let flags = le_u16(h, 6);
        let name_len = usize::from(le_u16(h, 26));
        self.entry = Entry {
            flags,
            method: le_u16(h, 8),
            crc: le_u32(h, 14),
            compressed_size: u64::from(le_u32(h, 18)),
            uncompressed_size: u64::from(le_u32(h, 22)),
            descriptor: flags & ZIP_FLAG_DATA_DESCRIPTOR != 0,
            zip64: false,
            target: name_len == SLICE_INFO_MEMBER.len(),
            extra_len: usize::from(le_u16(h, 28)),
        };
        self.extra_kept = 0;
        self.state = State::Name {
            left: name_len,
            at: 0,
        };
    }

    /// The header is whole: decide what to do with the entry's data.
    fn begin_entry(&mut self) -> Result<(), Error> {
        let entry = &mut self.entry;
        let zip64_field = find_extra(&self.extra[..self.extra_kept], ZIP64_EXTRA_ID);
        entry.zip64 = zip64_field.is_some();
        // The Zip64 record holds only the sizes whose 32-bit field is the marker, uncompressed
        // first. An entry with a data descriptor leaves them in the descriptor.
        let mut at = 0;
        let marker = u64::from(ZIP64_SIZE_MARKER);
        let (mut uncompressed, mut compressed) = (entry.uncompressed_size, entry.compressed_size);
        for (size, is_marker) in [
            (&mut uncompressed, entry.uncompressed_size == marker),
            (&mut compressed, entry.compressed_size == marker),
        ] {
            if is_marker {
                match zip64_field.and_then(|z| z.get(at..at + 8)) {
                    Some(field) => *size = le_u64(field, 0),
                    None if entry.descriptor => {}
                    None => {
                        return Err(violation("Zip64 size marker without a Zip64 extra field"));
                    }
                }
                at += 8;
            }
        }
        entry.uncompressed_size = uncompressed;
        entry.compressed_size = compressed;
        if !entry.target {
            self.state = if entry.descriptor {
                self.scan.held_len = 0;
                self.scan.before = 0;
                State::Scan
            } else {
                State::Skip {
                    left: entry.compressed_size,
                }
            };
            return Ok(());
        }
        if entry.flags & ZIP_FLAG_ENCRYPTED != 0 {
            return Err(member_violation(SLICE_INFO_MEMBER, "is encrypted"));
        }
        if !entry.descriptor {
            let size = entry.uncompressed_size;
            if usize::try_from(size).map_or(true, |s| s > self.out.capacity()) {
                return Err(too_large(self.out.capacity(), Some(size)));
            }
            self.out.expect_len(size as usize);
        }
        match entry.method {
            ZIP_METHOD_DEFLATE => self.state = State::Inflate,
            ZIP_METHOD_STORED if !entry.descriptor => {
                if entry.compressed_size != entry.uncompressed_size {
                    return Err(member_violation(
                        SLICE_INFO_MEMBER,
                        "is stored with two different sizes",
                    ));
                }
                self.state = State::Stored {
                    left: entry.compressed_size,
                };
            }
            ZIP_METHOD_STORED => {
                self.scan.held_len = 0;
                self.scan.before = 0;
                self.state = State::Scan;
            }
            _ => {
                return Err(member_violation(
                    SLICE_INFO_MEMBER,
                    "uses a compression method other than stored or deflate",
                ));
            }
        }
        Ok(())
    }

    /// Writes stored target bytes to the output.
    fn append_output(&mut self, bytes: &[u8]) -> Result<(), Error> {
        if bytes.is_empty() {
            return Ok(());
        }
        let end = self.out_pos + bytes.len();
        self.out
            .room(end)
            .map_err(|OutputFull| too_large(self.out.capacity(), self.known_size()))?;
        self.out.bytes_mut()[self.out_pos..end].copy_from_slice(bytes);
        self.out_pos = end;
        Ok(())
    }

    /// The member's inflated size when its header gave one.
    fn known_size(&self) -> Option<u64> {
        (!self.entry.descriptor).then_some(self.entry.uncompressed_size)
    }

    /// Checks a stored target of known size once all of it has passed.
    fn stored_done(&mut self) -> Result<(), Error> {
        if crc32(&self.out.bytes_mut()[..self.out_pos]) != self.entry.crc {
            return Err(member_violation(SLICE_INFO_MEMBER, "fails its CRC-32"));
        }
        self.state = State::Done;
        Ok(())
    }

    /// Inflates `data`, returning how much of it the deflate stream used and whether the stream ended.
    fn inflate(&mut self, data: &[u8]) -> Result<(usize, bool), Error> {
        const FLAGS: u32 = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF
            | inflate_flags::TINFL_FLAG_HAS_MORE_INPUT;
        let mut inflater = self.inflater.take().unwrap_or_default();
        let mut used_total = 0;
        loop {
            let (status, used, wrote) = decompress(
                &mut inflater,
                &data[used_total..],
                self.out.bytes_mut(),
                self.out_pos,
                FLAGS,
            );
            used_total += used;
            self.in_total += used as u64;
            self.out_pos += wrote;
            match status {
                TINFLStatus::Done => return Ok((used_total, true)),
                TINFLStatus::NeedsMoreInput => {
                    self.inflater = Some(inflater);
                    return Ok((used_total, false));
                }
                // The output is full. `miniz_oxide` also says this when the stream merely
                // needs more input and the output happens to be full, as it is when the member
                // exactly fits: with no input left that case waits for the next chunk, and
                // anything still pending shows as unconsumed input then.
                TINFLStatus::HasMoreOutput => {
                    if self.out.room(self.out_pos + 1).is_err() {
                        if used_total == data.len() {
                            self.inflater = Some(inflater);
                            return Ok((used_total, false));
                        }
                        return Err(too_large(self.out.capacity(), self.known_size()));
                    }
                }
                _ => return Err(member_violation(SLICE_INFO_MEMBER, "fails to inflate")),
            }
        }
    }

    /// The deflate stream ended: check it against the header, or wait for the descriptor.
    fn inflate_done(&mut self) -> Result<(), Error> {
        self.out_crc = crc32(&self.out.bytes_mut()[..self.out_pos]);
        if self.entry.descriptor {
            self.state = State::Descriptor { have: 0 };
            return Ok(());
        }
        if self.out_pos as u64 != self.entry.uncompressed_size
            || self.in_total != self.entry.compressed_size
            || self.out_crc != self.entry.crc
        {
            return Err(member_violation(
                SLICE_INFO_MEMBER,
                "fails its size or CRC-32",
            ));
        }
        self.state = State::Done;
        Ok(())
    }

    /// Checks the data descriptor once it is whole.
    fn check_descriptor(&mut self) -> Result<(), Error> {
        let State::Descriptor { have } = self.state else {
            return Ok(());
        };
        if have < 4 {
            return Ok(());
        }
        // The CRC-32 is known, which tells the optional signature apart from a CRC equal to it.
        let signed = self.desc[..4] == ZIP_DESCRIPTOR_SIG && le_u32(&self.desc, 0) != self.out_crc;
        let at = if signed { 4 } else { 0 };
        let width = if self.entry.zip64 { 8 } else { 4 };
        if have < at + 4 + 2 * width {
            return Ok(());
        }
        let size = |off: usize| {
            if width == 8 {
                le_u64(&self.desc, off)
            } else {
                u64::from(le_u32(&self.desc, off))
            }
        };
        if le_u32(&self.desc, at) != self.out_crc
            || size(at + 4) != self.in_total
            || size(at + 4 + width) != self.out_pos as u64
        {
            return Err(member_violation(
                SLICE_INFO_MEMBER,
                "disagrees with its data descriptor (CRC-32 or size)",
            ));
        }
        self.state = State::Done;
        Ok(())
    }

    /// Looks through `data` for the descriptor that ends the current entry, and returns what is left after it.
    ///
    /// The entry's bytes before the descriptor go to the output when it is the target. Up to
    /// `SCAN_HOLD - 1` bytes are held back for the next call, because a descriptor and the
    /// header after it must be seen whole.
    fn scan<'d>(&mut self, data: &'d [u8]) -> Result<&'d [u8], Error> {
        let sizes = if self.entry.zip64 { 16 } else { 8 };
        let need = 12 + sizes;
        let held = self.scan.held;
        let held_len = self.scan.held_len;
        let before = self.scan.before;
        let total = held_len + data.len();
        let at = |i: usize| -> u8 {
            if i < held_len {
                held[i]
            } else {
                data[i - held_len]
            }
        };
        let mut p = 0;
        let mut found = None;
        while p + need <= total {
            if let Some(hit) = descriptor_at(&at, p, before + p as u64, sizes) {
                found = Some(hit);
                break;
            }
            p += 1;
        }

        // Everything before `p` is the entry's data.
        if self.entry.target {
            if p <= held_len {
                self.append_output(&held[..p])?;
            } else {
                self.append_output(&held[..held_len])?;
                self.append_output(&data[..p - held_len])?;
            }
        }

        let Some((desc_len, crc_at)) = found else {
            let mut new_held = [0u8; SCAN_HOLD];
            for (k, slot) in new_held.iter_mut().enumerate().take(total - p) {
                *slot = at(p + k);
            }
            self.scan = Scan {
                held: new_held,
                held_len: total - p,
                before: before + p as u64,
            };
            return Ok(&[]);
        };

        if self.entry.target {
            let crc =
                u32::from_le_bytes([at(crc_at), at(crc_at + 1), at(crc_at + 2), at(crc_at + 3)]);
            if crc32(&self.out.bytes_mut()[..self.out_pos]) != crc {
                return Err(member_violation(
                    SLICE_INFO_MEMBER,
                    "disagrees with its data descriptor (CRC-32 or size)",
                ));
            }
            self.state = State::Done;
            return Ok(&[]);
        }

        // The next header starts right after the descriptor, partly in the held bytes perhaps.
        let end = p + desc_len;
        self.state = State::Fixed { have: 0 };
        if end < held_len {
            let mut replay = [0u8; SCAN_HOLD];
            let n = held_len - end;
            replay[..n].copy_from_slice(&held[end..held_len]);
            self.feed(&replay[..n])?;
        }
        Ok(&data[end.saturating_sub(held_len)..])
    }
}

/// Whether a data descriptor starts at `p` of the scanned bytes, after `before_p` bytes of the entry's data.
///
/// A descriptor states the compressed size, which must equal the data before it, and a ZIP
/// header must follow (`walk_front`'s test for a deflated entry's end). Returns its length and
/// where its CRC-32 sits.
fn descriptor_at(
    at: &impl Fn(usize) -> u8,
    p: usize,
    data_len: u64,
    sizes: usize,
) -> Option<(usize, usize)> {
    let width = sizes / 2;
    let size = |i: usize| {
        (0..width)
            .rev()
            .fold(0u64, |acc, k| (acc << 8) | u64::from(at(i + k)))
    };
    let header_follows = |i: usize| {
        let sig = [at(i), at(i + 1), at(i + 2), at(i + 3)];
        sig == ZIP_LOCAL_HEADER_SIG || sig == ZIP_CENTRAL_HEADER_SIG
    };
    if at(p) == ZIP_DESCRIPTOR_SIG[0]
        && [at(p), at(p + 1), at(p + 2), at(p + 3)] == ZIP_DESCRIPTOR_SIG
        && size(p + 8) == data_len
        && header_follows(p + 8 + sizes)
    {
        return Some((8 + sizes, p + 4));
    }
    if at(p + 4) == data_len.to_le_bytes()[0]
        && size(p + 4) == data_len
        && header_follows(p + 4 + sizes)
    {
        return Some((4 + sizes, p));
    }
    None
}

/// The error for a member that doesn't fit the output.
fn too_large(capacity: usize, needed: Option<u64>) -> Error {
    match needed {
        Some(needed) => Error::InvalidArgument(
            format!(
                "{SLICE_INFO_MEMBER} inflates to {needed} bytes, but the output holds {capacity}"
            )
            .into(),
        ),
        None => Error::InvalidArgument(
            format!("{SLICE_INFO_MEMBER} inflates to more than the output's {capacity} bytes")
                .into(),
        ),
    }
}

#[cfg(test)]
mod tests;
