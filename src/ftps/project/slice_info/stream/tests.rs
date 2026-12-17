#[cfg(not(feature = "std"))]
use alloc::format;
#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::super::parse_sliced_for;
use super::*;
#[cfg(not(feature = "std"))]
use alloc::borrow::Cow;
#[cfg(feature = "std")]
use std::borrow::Cow;

use crate::ftps::project::arena::OUTPUT_GROW_STEP;
use crate::ftps::project::{ImageKinds, SliceArena, VecArena};
use crate::mqtt::BedType;

/// What a finished stream kept, with the bytes of its arena.
struct Kept {
    parts: ProjectParts,
    bytes: Vec<u8>,
}

impl Kept {
    fn of(&self, span: &Option<crate::ftps::project::read::Span>) -> Option<&[u8]> {
        span.clone().map(|span| &self.bytes[span])
    }

    fn slice_info(&self) -> Option<&[u8]> {
        self.of(&self.parts.slice_info)
    }

    fn model_settings(&self) -> Option<&[u8]> {
        self.of(&self.parts.model_settings)
    }
}

/// Finishes `stream` and copies what it kept out of its arena.
fn finish(stream: ProjectStream<VecArena>) -> Result<Kept, Error> {
    let (parts, arena) = stream.finish()?;
    let bytes = arena.into_bytes(parts.used).into_owned();
    Ok(Kept { parts, bytes })
}

const XML: &str = "<config>\n  <plate>\n    <metadata key=\"index\" value=\"1\"/>\n    \
                   <metadata key=\"printer_model_id\" value=\"N7\"/>\n  </plate>\n</config>\n";

/// One archive entry, in the shape the slicers write unless a field says otherwise.
struct M<'a> {
    name: &'a str,
    method: u16,
    raw: &'a [u8],
    /// Flag bit 3: sizes in a data descriptor after the data.
    bit3: bool,
    /// Zip64: a Zip64 extra field, and 8-byte sizes in the descriptor or `0xFFFFFFFF` in the header.
    zip64: bool,
    /// The descriptor opens with `PK\x07\x08`.
    signed: bool,
    /// Writes a wrong CRC-32.
    bad_crc: bool,
}

impl<'a> M<'a> {
    fn new(name: &'a str, method: u16, raw: &'a [u8]) -> Self {
        Self {
            name,
            method,
            raw,
            bit3: true,
            zip64: false,
            signed: true,
            bad_crc: false,
        }
    }

    fn target(method: u16) -> M<'static> {
        M::new(SLICE_INFO_MEMBER, method, XML.as_bytes())
    }
}

fn entry(out: &mut Vec<u8>, m: &M) {
    let data = if m.method == ZIP_METHOD_DEFLATE {
        miniz_oxide::deflate::compress_to_vec(m.raw, 6)
    } else {
        m.raw.to_vec()
    };
    let crc = crc32(m.raw) ^ u32::from(m.bad_crc);
    let flags: u16 = if m.bit3 { 0x0808 } else { 0x0800 };
    out.extend_from_slice(b"PK\x03\x04");
    out.extend_from_slice(&20u16.to_le_bytes());
    out.extend_from_slice(&flags.to_le_bytes());
    out.extend_from_slice(&m.method.to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    if m.bit3 {
        out.extend_from_slice(&[0; 12]);
    } else {
        out.extend_from_slice(&crc.to_le_bytes());
        let (c, u) = if m.zip64 {
            (u32::MAX, u32::MAX)
        } else {
            (data.len() as u32, m.raw.len() as u32)
        };
        out.extend_from_slice(&c.to_le_bytes());
        out.extend_from_slice(&u.to_le_bytes());
    }
    out.extend_from_slice(&(m.name.len() as u16).to_le_bytes());
    let extra_len: u16 = if m.zip64 { 20 } else { 0 };
    out.extend_from_slice(&extra_len.to_le_bytes());
    out.extend_from_slice(m.name.as_bytes());
    if m.zip64 {
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(&(m.raw.len() as u64).to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
    }
    out.extend_from_slice(&data);
    if m.bit3 {
        if m.signed {
            out.extend_from_slice(b"PK\x07\x08");
        }
        out.extend_from_slice(&crc.to_le_bytes());
        if m.zip64 {
            out.extend_from_slice(&(data.len() as u64).to_le_bytes());
            out.extend_from_slice(&(m.raw.len() as u64).to_le_bytes());
        } else {
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(m.raw.len() as u32).to_le_bytes());
        }
    }
}

/// The entries, then a central directory and an end record.
fn archive(members: &[M]) -> Vec<u8> {
    let mut out = Vec::new();
    for m in members {
        entry(&mut out, m);
    }
    out.extend_from_slice(b"PK\x01\x02");
    out.extend_from_slice(&[0; 42]);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 18]);
    out
}

/// Bytes that don't compress, from a fixed generator.
fn noise(len: usize) -> Vec<u8> {
    let mut state = 0x1234_5678u32;
    (0..len)
        .map(|_| {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (state >> 24) as u8
        })
        .collect()
}

/// Every kind of member capped at `cap` bytes.
fn caps(cap: usize) -> MemberCaps {
    MemberCaps {
        slice_info: cap,
        model_settings: cap,
        project_settings: cap,
        image: cap,
        filament_sequence: cap,
    }
}

/// A read of `slice_info.config` alone.
fn slice_options() -> ProjectReadOptions {
    ProjectReadOptions::default().slice_info()
}

/// Feeds `bytes` in `chunk`-sized pieces, as a download would, into a stream whose members hold `cap` bytes.
fn read(bytes: &[u8], chunk: usize, cap: usize) -> Result<Vec<u8>, Error> {
    let mut stream = ProjectStream::with_caps(&slice_options(), caps(cap), VecArena::unbounded());
    for piece in bytes.chunks(chunk) {
        if stream.feed(piece)? == Flow::Done {
            break;
        }
    }
    Ok(finish(stream)?
        .slice_info()
        .expect("slice_info was asked for")
        .to_vec())
}

/// The chunk sizes every read test runs at: a byte, a header split mid-way, a page, and everything.
const CHUNKS: [usize; 5] = [1, 7, 33, 4096, usize::MAX];

fn assert_reads_xml(bytes: &[u8]) {
    for chunk in CHUNKS {
        let got = read(bytes, chunk.min(bytes.len()), 4096)
            .unwrap_or_else(|e| panic!("chunk {chunk}: {e:?}"));
        assert_eq!(got, XML.as_bytes(), "chunk {chunk}");
    }
}

#[test]
fn test_stream_finds_a_deflated_member_after_other_members() {
    let gcode = noise(70_000);
    let png = b"\x89PNG not walked, only scanned";
    let bytes = archive(&[
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, png),
        M::new("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::target(ZIP_METHOD_DEFLATE),
        M::new("Metadata/model_settings.config", ZIP_METHOD_DEFLATE, b"x"),
    ]);
    assert_reads_xml(&bytes);
    assert_eq!(parse_sliced_for(XML).unwrap().as_deref(), Some("N7"));
}

#[test]
fn test_stream_finds_the_first_member_and_stops_without_the_rest() {
    let bytes = archive(&[M::target(ZIP_METHOD_DEFLATE)]);
    let mut stream = ProjectStream::new(&slice_options(), VecArena::unbounded());
    // The descriptor is the last thing the stream needs: it is done before the central directory.
    let end = bytes.len() - (4 + 42 + 4 + 18);
    assert_eq!(stream.feed(&bytes[..end - 1]).unwrap(), Flow::More);
    assert_eq!(stream.feed(&bytes[end - 1..end]).unwrap(), Flow::Done);
    assert!(stream.is_complete());
}

#[test]
fn test_stream_reads_stored_members() {
    // Flag bit 3, so the end is found by the descriptor scan.
    let with_descriptor = archive(&[
        M::new("a.bin", ZIP_METHOD_STORED, &noise(500)),
        M::target(ZIP_METHOD_STORED),
    ]);
    assert_reads_xml(&with_descriptor);
    // No flag bit 3, so the header's size says where it ends.
    let mut target = M::target(ZIP_METHOD_STORED);
    target.bit3 = false;
    let known = archive(&[M::new("a.bin", ZIP_METHOD_STORED, &noise(500)), target]);
    assert_reads_xml(&known);
}

#[test]
fn test_stream_reads_a_deflated_member_whose_header_has_its_sizes() {
    let mut skipped = M::new("a.bin", ZIP_METHOD_DEFLATE, b"abcabcabc");
    skipped.bit3 = false;
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.bit3 = false;
    assert_reads_xml(&archive(&[skipped, target]));
}

#[test]
fn test_stream_reads_a_descriptor_without_a_signature() {
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.signed = false;
    let (n900, n300) = (noise(900), noise(300));
    let mut skipped = M::new("a.bin", ZIP_METHOD_DEFLATE, &n900);
    skipped.signed = false;
    let mut skipped_stored = M::new("b.bin", ZIP_METHOD_STORED, &n300);
    skipped_stored.signed = false;
    assert_reads_xml(&archive(&[skipped, skipped_stored, target]));
}

#[test]
fn test_stream_follows_zip64_sizes() {
    // A skipped entry whose header sizes are the marker, and a Zip64 descriptor after another.
    let n700 = noise(700);
    let mut sized = M::new("a.bin", ZIP_METHOD_STORED, &n700);
    sized.bit3 = false;
    sized.zip64 = true;
    let mut described = M::new("b.bin", ZIP_METHOD_DEFLATE, &n700);
    described.zip64 = true;
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.zip64 = true;
    assert_reads_xml(&archive(&[sized, described, target]));
    // The target itself with marker sizes in its header.
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.zip64 = true;
    target.bit3 = false;
    assert_reads_xml(&archive(&[target]));
}

#[test]
fn test_stream_skips_data_that_looks_like_a_descriptor() {
    // After 10 bytes, 12 bytes that read as a signed descriptor naming 0 compressed bytes,
    // followed by a header: the size doesn't match the 10 bytes before it.
    let mut decoy = noise(10);
    decoy.extend_from_slice(b"PK\x07\x08");
    decoy.extend_from_slice(&[0; 8]);
    decoy.extend_from_slice(b"PK\x03\x04");
    decoy.extend_from_slice(&noise(200));
    let bytes = archive(&[
        M::new("a.bin", ZIP_METHOD_STORED, &decoy),
        M::target(ZIP_METHOD_DEFLATE),
    ]);
    assert_reads_xml(&bytes);
}

#[test]
fn test_stream_reports_a_missing_member_at_the_central_directory() {
    let bytes = archive(&[M::new("a.bin", ZIP_METHOD_DEFLATE, b"hello")]);
    for chunk in CHUNKS {
        let result = read(&bytes, chunk.min(bytes.len()), 4096);
        assert!(
            matches!(&result, Err(Error::NotSliced(m)) if m.contains("no Metadata/slice_info.config")),
            "chunk {chunk}: {result:?}"
        );
    }
    // An archive with no entries is just the end record.
    let mut empty = b"PK\x05\x06".to_vec();
    empty.extend_from_slice(&[0; 18]);
    assert!(matches!(read(&empty, 5, 64), Err(Error::NotSliced(_))));
}

#[test]
fn test_stream_refuses_a_member_larger_than_the_buffer() {
    let big = "<config>".to_owned() + &"x".repeat(5000) + "</config>";
    let mut target = M::new(SLICE_INFO_MEMBER, ZIP_METHOD_DEFLATE, big.as_bytes());
    // Flag bit 3: the size isn't known until the member has been inflated.
    let bytes = archive(&[M::new("a", ZIP_METHOD_STORED, b"a"), target_clone(&target)]);
    for chunk in [1, 4096] {
        let result = read(&bytes, chunk, 1000);
        assert!(
            matches!(&result, Err(Error::InvalidProjectFile(m)) if m.contains("inflates past its 1 000-byte limit")),
            "{result:?}"
        );
    }
    // With its size in the header, the message names it, before any of the member is read.
    target.bit3 = false;
    let result = read(&archive(&[target]), 4096, 1000);
    assert!(
        matches!(&result, Err(Error::InvalidProjectFile(m)) if m.contains("(inflated, 5 017 bytes)") && m.contains("1 000-byte limit")),
        "{result:?}"
    );
}

fn target_clone<'a>(m: &M<'a>) -> M<'a> {
    M {
        name: m.name,
        method: m.method,
        raw: m.raw,
        bit3: m.bit3,
        zip64: m.zip64,
        signed: m.signed,
        bad_crc: m.bad_crc,
    }
}

#[test]
fn test_stream_fits_a_member_exactly_the_size_of_the_buffer() {
    for method in [ZIP_METHOD_DEFLATE, ZIP_METHOD_STORED] {
        let bytes = archive(&[M::target(method)]);
        for chunk in CHUNKS {
            let got = read(&bytes, chunk.min(bytes.len()), XML.len())
                .unwrap_or_else(|e| panic!("method {method}, chunk {chunk}: {e:?}"));
            assert_eq!(got, XML.as_bytes());
        }
        let short = read(&bytes, 4096, XML.len() - 1);
        assert!(
            matches!(short, Err(Error::InvalidProjectFile(_))),
            "{short:?}"
        );
    }
}

#[test]
fn test_stream_refuses_a_failed_crc_size_or_inflate() {
    let mut bad = M::target(ZIP_METHOD_DEFLATE);
    bad.bad_crc = true;
    for chunk in [1, 4096] {
        assert!(matches!(
            read(&archive(&[target_clone(&bad)]), chunk, 4096),
            Err(Error::InvalidProjectFile(_))
        ));
    }
    let mut bad_stored = M::target(ZIP_METHOD_STORED);
    bad_stored.bad_crc = true;
    assert!(matches!(
        read(&archive(&[target_clone(&bad_stored)]), 4096, 4096),
        Err(Error::InvalidProjectFile(_))
    ));
    bad_stored.bit3 = false;
    assert!(matches!(
        read(&archive(&[bad_stored]), 4096, 4096),
        Err(Error::InvalidProjectFile(_))
    ));
    bad.bit3 = false;
    assert!(matches!(
        read(&archive(&[bad]), 4096, 4096),
        Err(Error::InvalidProjectFile(_))
    ));
    // Corrupt deflate data.
    let mut bytes = archive(&[M::target(ZIP_METHOD_DEFLATE)]);
    let at = 30 + SLICE_INFO_MEMBER.len();
    bytes[at] = 0xFF;
    bytes[at + 1] = 0xFF;
    assert!(matches!(
        read(&bytes, 4096, 4096),
        Err(Error::InvalidProjectFile(_))
    ));
}

#[test]
fn test_stream_refuses_what_it_cannot_follow() {
    // Not a ZIP.
    assert!(matches!(
        read(b"this is not an archive at all", 4, 64),
        Err(Error::InvalidProjectFile(_))
    ));
    // An unknown method on the target.
    let mut odd = M::target(ZIP_METHOD_STORED);
    odd.method = 14;
    assert!(matches!(
        read(&archive(&[odd]), 4096, 4096),
        Err(Error::InvalidProjectFile(_))
    ));
    // The transfer ends inside the archive.
    let bytes = archive(&[
        M::new("a.bin", ZIP_METHOD_STORED, &noise(400)),
        M::target(ZIP_METHOD_DEFLATE),
    ]);
    for cut in [10, 100, 300, 460] {
        let result = read(&bytes[..cut], 16, 4096);
        assert!(
            matches!(&result, Err(Error::InvalidProjectFile(_))),
            "cut {cut}: {result:?}"
        );
    }
}

/// The arena's `Vec` after a single-member read, cut to the bytes written.
fn owned_vec(stream: ProjectStream<VecArena>) -> Vec<u8> {
    let (parts, arena) = stream.finish().unwrap();
    match arena.into_bytes(parts.used) {
        Cow::Owned(vec) => vec,
        Cow::Borrowed(_) => unreachable!("a VecArena owns its bytes"),
    }
}

#[test]
fn test_vec_arena_grows_to_the_members_real_size() {
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.bit3 = false;
    let bytes = archive(&[target]);
    let mut stream =
        ProjectStream::with_caps(&slice_options(), caps(1 << 20), VecArena::unbounded());
    assert_eq!(stream.feed(&bytes).unwrap(), Flow::Done);
    // The header's size sized it exactly: nothing was reserved past what the member needed.
    let vec = owned_vec(stream);
    assert_eq!(vec.len(), XML.len());
    assert_eq!(vec.capacity(), XML.len());
    assert_eq!(vec, XML.as_bytes());

    // Without a size in the header it grows in steps and is cut to its length.
    let mut stream =
        ProjectStream::with_caps(&slice_options(), caps(1 << 20), VecArena::unbounded());
    for piece in archive(&[M::target(ZIP_METHOD_DEFLATE)]).chunks(9) {
        stream.feed(piece).unwrap();
    }
    let vec = owned_vec(stream);
    assert!(vec.capacity() < 2 * OUTPUT_GROW_STEP);
    assert_eq!(vec, XML.as_bytes());

    // Past the cap.
    let big = "y".repeat(3000);
    let bytes = archive(&[M::new(
        SLICE_INFO_MEMBER,
        ZIP_METHOD_DEFLATE,
        big.as_bytes(),
    )]);
    let mut stream = ProjectStream::with_caps(&slice_options(), caps(1000), VecArena::unbounded());
    let result = bytes.chunks(64).try_for_each(|c| stream.feed(c).map(drop));
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
}

#[test]
fn test_stream_keeps_the_filament_sequence_and_settles_its_absence_at_the_central_directory() {
    let options = ProjectReadOptions::default().filament_sequence();
    let json = br#"{"plate_1": {"filament_sequence": [1, 2]}}"#;
    let bytes = archive(&[
        M::new("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &noise(100)),
        M::new(FILAMENT_SEQUENCE_MEMBER, ZIP_METHOD_DEFLATE, json),
        M::new("Metadata/other.bin", ZIP_METHOD_STORED, b"x"),
    ]);
    for chunk in CHUNKS {
        let (_, stream) = run(&options, &bytes, chunk.min(bytes.len()));
        // Captured: nothing after the member is needed.
        assert!(stream.is_complete(), "chunk {chunk}");
        let kept = finish(stream).unwrap();
        assert_eq!(kept.of(&kept.parts.filament_sequence), Some(&json[..]));
    }

    // Absent: the stream is not done at the last entry, only at the central directory.
    let bytes = archive(&[M::new(
        "Metadata/plate_1.gcode",
        ZIP_METHOD_DEFLATE,
        &noise(100),
    )]);
    let tail = 4 + 42 + 4 + 18;
    let mut stream = ProjectStream::new(&options, VecArena::unbounded());
    assert_eq!(
        stream.feed(&bytes[..bytes.len() - tail]).unwrap(),
        Flow::More
    );
    assert!(matches!(
        ProjectStream::<VecArena>::finish(stream),
        Err(Error::InvalidProjectFile(_))
    ));
    let mut stream = ProjectStream::new(&options, VecArena::unbounded());
    assert_eq!(stream.feed(&bytes).unwrap(), Flow::More);
    assert!(!stream.is_complete());
    let kept = finish(stream).unwrap();
    assert_eq!(kept.parts.filament_sequence, None);

    // Its own cap.
    let big = "y".repeat(3000);
    let bytes = archive(&[M::new(
        FILAMENT_SEQUENCE_MEMBER,
        ZIP_METHOD_DEFLATE,
        big.as_bytes(),
    )]);
    let mut stream = ProjectStream::with_caps(&options, caps(1000), VecArena::unbounded());
    let result = bytes.chunks(64).try_for_each(|c| stream.feed(c).map(drop));
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
}

#[test]
fn test_sink_reports_completion_as_a_stop() {
    let bytes = archive(&[M::target(ZIP_METHOD_DEFLATE)]);
    let mut stream = ProjectStream::new(&slice_options(), VecArena::unbounded());
    let result = stream.sink(&bytes);
    assert!(result.is_err() && stream.is_complete(), "{result:?}");
    let text: String =
        String::from_utf8(finish(stream).unwrap().slice_info().unwrap().to_vec()).unwrap();
    assert_eq!(text, XML);
}

// ---- Several parts in one pass ----

const MODEL_SETTINGS_XML: &str = "<config>\n  <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n  </plate>\n  \
                                  <plate>\n    <metadata key=\"plater_id\" value=\"2\"/>\n    \
                                  <metadata key=\"bed_type\" value=\"Cool Plate\"/>\n  </plate>\n</config>\n";
const PROJECT_SETTINGS_JSON: &str = r#"{"curr_bed_type": "Textured PEI Plate"}"#;

/// A two-plate file in BambuStudio's order, and offsets the early-stop tests compare against.
struct Dialog {
    bytes: Vec<u8>,
    /// Offset just after the name of `Metadata/plate_1.gcode`.
    gcode_name_end: usize,
    /// Offset just after the descriptor of `Metadata/slice_info.config`.
    slice_info_end: usize,
}

fn dialog_archive() -> Dialog {
    let png = |seed: u8| {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend_from_slice(&noise(300 + usize::from(seed)));
        bytes
    };
    let (p1, p1s, p1k, p2, p2s) = (png(1), png(2), png(3), png(4), png(5));
    let gcode = noise(5000);
    let front: Vec<M> = vec![
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &p1),
        M::new("Metadata/plate_1_small.png", ZIP_METHOD_STORED, &p1s),
        M::new("Metadata/pick_1.png", ZIP_METHOD_STORED, &p1k),
        M::new("Metadata/plate_2.png", ZIP_METHOD_STORED, &p2),
        M::new("Metadata/plate_2_small.png", ZIP_METHOD_STORED, &p2s),
        M::new("Metadata/plate_1.json", ZIP_METHOD_DEFLATE, b"{}"),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new(
            "Metadata/project_settings.config",
            ZIP_METHOD_DEFLATE,
            PROJECT_SETTINGS_JSON.as_bytes(),
        ),
        M::new(
            "Metadata/plate_1.gcode.md5",
            ZIP_METHOD_STORED,
            b"0123456789abcdef",
        ),
        M::new(
            "Metadata/plate_2.gcode.md5",
            ZIP_METHOD_STORED,
            b"fedcba9876543210",
        ),
    ];
    let mut bytes = Vec::new();
    for m in &front {
        entry(&mut bytes, m);
    }
    let gcode_name_end = bytes.len() + 30 + "Metadata/plate_1.gcode".len();
    let rest: Vec<M> = vec![
        M::new("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new("Metadata/plate_2.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new(
            "Metadata/model_settings.config",
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::target(ZIP_METHOD_DEFLATE),
    ];
    for m in &rest {
        entry(&mut bytes, m);
    }
    let slice_info_end = bytes.len();
    entry(
        &mut bytes,
        &M::new("Metadata/filament_sequence.json", ZIP_METHOD_DEFLATE, b"{}"),
    );
    bytes.extend_from_slice(b"PK\x01\x02");
    bytes.extend_from_slice(&[0; 42]);
    bytes.extend_from_slice(b"PK\x05\x06");
    bytes.extend_from_slice(&[0; 18]);
    Dialog {
        bytes,
        gcode_name_end,
        slice_info_end,
    }
}

/// Feeds `bytes` in `chunk`-sized pieces until the stream says done; returns the bytes given by then, and the stream.
fn run(
    options: &ProjectReadOptions,
    bytes: &[u8],
    chunk: usize,
) -> (usize, ProjectStream<VecArena>) {
    let mut stream = ProjectStream::new(options, VecArena::unbounded());
    let mut fed = 0;
    for piece in bytes.chunks(chunk) {
        fed += piece.len();
        if stream.feed(piece).unwrap() == Flow::Done {
            return (fed, stream);
        }
    }
    (fed, stream)
}

#[test]
fn test_stream_reads_a_whole_print_dialog_in_one_pass() {
    let dialog = dialog_archive();
    for chunk in [1, 7, 33, 4096, usize::MAX] {
        let (fed, stream) = run(
            &ProjectReadOptions::print_dialog(),
            &dialog.bytes,
            chunk.min(dialog.bytes.len()),
        );
        assert!(stream.is_complete(), "chunk {chunk}");
        // It is done when the last wanted part, `slice_info.config`, is whole: with a chunk of
        // one byte exactly there; a larger chunk may carry some of what follows.
        assert!(fed >= dialog.slice_info_end, "chunk {chunk}: {fed}");
        if chunk == 1 {
            assert_eq!(fed, dialog.slice_info_end);
        }
        let kept = finish(stream).unwrap();
        let parts = &kept.parts;
        assert_eq!(parts.gcode_plates, Some(vec![1, 2]));
        assert_eq!(kept.slice_info(), Some(XML.as_bytes()));
        assert_eq!(kept.model_settings(), Some(MODEL_SETTINGS_XML.as_bytes()));
        // The member is scanned, not kept: only its bed type is recorded.
        assert_eq!(
            parts.project.as_ref().map(|p| p.bed),
            Some(Some(BedType::TexturedPeiPlate))
        );
        let kinds: Vec<_> = parts.images.iter().map(|(p, k, _)| (*p, *k)).collect();
        assert_eq!(
            kinds,
            vec![(1, ImageKind::Small), (2, ImageKind::Small)],
            "print_dialog keeps plate_<N>_small.png only"
        );
        // Nothing of project_settings.config is in the arena: the kept members are the rest.
        assert_eq!(
            parts.used,
            XML.len()
                + MODEL_SETTINGS_XML.len()
                + parts.images.iter().map(|(.., s)| s.len()).sum::<usize>()
        );
    }
}

#[test]
fn test_stream_stops_in_the_front_for_plates_and_images() {
    let dialog = dialog_archive();
    let options = ProjectReadOptions::default()
        .gcode_plates()
        .images(PlateSelection::All, ImageKinds::PLATE | ImageKinds::PICK);
    for chunk in [1, 7, 4096] {
        let (fed, stream) = run(&options, &dialog.bytes, chunk);
        // The first G-code entry's name is the first thing that proves the front is over.
        if chunk == 1 {
            assert_eq!(fed, dialog.gcode_name_end);
        }
        assert!(fed < dialog.gcode_name_end + chunk, "chunk {chunk}: {fed}");
        let (parts, _) = stream.finish().unwrap();
        assert_eq!(parts.gcode_plates, Some(vec![1, 2]));
        assert!(parts.image(1, ImageKind::Pick).is_some());
        assert!(parts.image(1, ImageKind::Plate).is_some());
        assert!(parts.image(2, ImageKind::Plate).is_some());
        assert_eq!(parts.images.len(), 3);
        assert!(parts.slice_info.is_none());
    }
}

#[test]
fn test_stream_stops_once_the_named_images_are_in() {
    let dialog = dialog_archive();
    let options = ProjectReadOptions::default().images(
        PlateSelection::Only(vec![1]),
        ImageKinds::PLATE | ImageKinds::SMALL,
    );
    let (fed, stream) = run(&options, &dialog.bytes, 1);
    // Before plate 2's images and well before the G-code: both asked-for images are in.
    let name = b"Metadata/plate_1_small.png";
    let small = dialog
        .bytes
        .windows(name.len())
        .position(|w| w == name)
        .unwrap();
    assert!(fed > small && fed < small + 400, "{fed}");
    let (parts, _) = stream.finish().unwrap();
    assert_eq!(parts.images.len(), 2);
    assert_eq!(
        parts.image(1, ImageKind::Plate).map(ExactSizeIterator::len),
        Some(308 + 1)
    );
    assert_eq!(
        parts.image(1, ImageKind::Small).map(ExactSizeIterator::len),
        Some(308 + 2)
    );
}

#[test]
fn test_stream_settles_absent_parts_at_the_central_directory() {
    // No model_settings or project_settings: the bed types read as absent, not as an error.
    let bytes = archive(&[
        M::new(
            "Metadata/plate_1.gcode.md5",
            ZIP_METHOD_STORED,
            b"0123456789abcdef",
        ),
        M::new("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &noise(900)),
        M::target(ZIP_METHOD_DEFLATE),
    ]);
    let options = ProjectReadOptions::print_dialog();
    for chunk in [1, 4096] {
        let (_, stream) = run(&options, &bytes, chunk);
        let (parts, _) = stream.finish().unwrap();
        assert_eq!(parts.gcode_plates, Some(vec![1]));
        assert!(parts.model_settings.is_none() && parts.project.as_ref().map(|p| p.bed).is_none());
        assert!(parts.slice_info.is_some());
        assert!(parts.images.is_empty());
    }
    // A missing slice_info.config is an error only when it was asked for.
    let none = archive(&[M::new("a.bin", ZIP_METHOD_DEFLATE, b"x")]);
    let (_, stream) = run(&options, &none, 4096);
    assert!(matches!(
        stream.finish(),
        Err(Error::NotSliced(m)) if m.contains("no Metadata/slice_info.config")
    ));
    let (_, stream) = run(&ProjectReadOptions::default().gcode_plates(), &none, 4096);
    assert_eq!(stream.finish().unwrap().0.gcode_plates, Some(Vec::new()));
}

#[test]
fn test_stream_ignores_a_name_longer_than_it_keeps_and_a_duplicate() {
    let long = format!("Metadata/{}slice_info.config", "x".repeat(80));
    let bytes = archive(&[
        M::new(&long, ZIP_METHOD_DEFLATE, b"decoy"),
        M::target(ZIP_METHOD_DEFLATE),
        // A second copy under the same name is skipped, not read over the first.
        M::new(SLICE_INFO_MEMBER, ZIP_METHOD_DEFLATE, b"<config/>"),
    ]);
    for chunk in [1, 5, 4096] {
        assert_eq!(
            read(&bytes, chunk, 4096).unwrap(),
            XML.as_bytes(),
            "{chunk}"
        );
    }
}

#[test]
fn test_stream_with_nothing_wanted_is_done_at_once() {
    let mut stream = ProjectStream::new(&ProjectReadOptions::default(), VecArena::unbounded());
    assert_eq!(stream.feed(b"anything").unwrap(), Flow::Done);
    assert!(stream.finish().is_ok());
}

#[test]
fn test_stream_refuses_an_image_over_its_cap() {
    let bytes = archive(&[M::new(
        "Metadata/plate_1.png",
        ZIP_METHOD_STORED,
        &noise(900),
    )]);
    let options = ProjectReadOptions::default().images(PlateSelection::All, ImageKinds::PLATE);
    let mut stream = ProjectStream::with_caps(&options, caps(500), VecArena::unbounded());
    let result = bytes.chunks(64).try_for_each(|c| stream.feed(c).map(drop));
    assert!(
        matches!(&result, Err(Error::InvalidProjectFile(m)) if m.contains("Metadata/plate_1.png") && m.contains("500")),
        "{result:?}"
    );
}

#[test]
fn test_stream_settles_images_at_the_first_entry_past_the_front() {
    // An unsliced project: images, `plate_<N>.json`, the model, then meshes, and no G-code.
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &noise(300)].concat();
    let meshes = noise(20_000);
    let bytes = archive(&[
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &png),
        M::new("Metadata/plate_1.json", ZIP_METHOD_DEFLATE, b"{}"),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new("3D/Objects/object_1.model", ZIP_METHOD_DEFLATE, &meshes),
    ]);
    let name = b"3D/3dmodel.model";
    let model_name_end = bytes.windows(name.len()).position(|w| w == name).unwrap() + name.len();
    let images = ProjectReadOptions::default().images(PlateSelection::All, ImageKinds::PLATE);
    for chunk in [1, 7] {
        let (fed, stream) = run(&images, &bytes, chunk);
        assert!(stream.is_complete(), "chunk {chunk}");
        assert!(fed >= model_name_end, "chunk {chunk}: {fed}");
        assert!(fed < model_name_end + chunk, "chunk {chunk}: {fed}");
        let (parts, _) = stream.finish().unwrap();
        assert!(parts.image(1, ImageKind::Plate).is_some());
    }
    // The G-code list is settled only by a G-code entry or the central directory: the same
    // file is read to its end.
    let (fed, stream) = run(&ProjectReadOptions::default().gcode_plates(), &bytes, 7);
    assert!(!stream.is_complete() || fed == bytes.len());
    assert_eq!(stream.finish().unwrap().0.gcode_plates, Some(Vec::new()));
    // An image after a non-front entry is not looked for: the read has settled by then.
    let late = archive(&[
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &png),
    ]);
    let (_, stream) = run(&images, &late, 4096);
    assert!(
        stream
            .finish()
            .unwrap()
            .0
            .image(1, ImageKind::Plate)
            .is_none()
    );
}

// ---- project_settings.config is scanned, not kept ----

/// A `project_settings.config` of about 80 KB that names `curr_bed_type` after 60 KB of other text.
///
/// The filler repeats a 20 KB run, so the deflate stream has matches reaching back across the
/// 32 KiB window's wrap.
fn big_project_settings() -> String {
    let run: String = noise(20_000)
        .iter()
        .map(|b| char::from(b'a' + b % 26))
        .collect();
    format!(
        "{{\"filler\": \"{run}{run}{run}\", \"curr_bed_type\": \"Cool Plate\", \"tail\": \"{run}\"}}"
    )
}

/// A buffer that holds the window and `extra` more bytes.
fn buffer_for_window(extra: usize) -> Vec<u8> {
    vec![0; INFLATE_WINDOW + extra]
}

fn bed_options() -> ProjectReadOptions {
    ProjectReadOptions::default().bed_types()
}

/// Feeds `bytes` in `chunk`-sized pieces into a stream over `buf`, and finishes it.
fn read_into(
    options: &ProjectReadOptions,
    buf: &mut [u8],
    bytes: &[u8],
    chunk: usize,
) -> Result<ProjectParts, Error> {
    let mut stream = ProjectStream::new(options, SliceArena::new(buf));
    for piece in bytes.chunks(chunk) {
        if stream.feed(piece)? == Flow::Done {
            break;
        }
    }
    stream.finish().map(|(parts, _)| parts)
}

#[test]
fn test_project_settings_is_scanned_past_the_window_without_being_kept() {
    let json = big_project_settings();
    assert!(json.len() > 2 * INFLATE_WINDOW);
    let bytes = archive(&[
        M::new(
            MODEL_SETTINGS_MEMBER,
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::new(PROJECT_SETTINGS_MEMBER, ZIP_METHOD_DEFLATE, json.as_bytes()),
    ]);
    // The buffer is smaller than the member: only the window and `model_settings.config` fit.
    for chunk in [1, 7, 4096, usize::MAX] {
        let mut buf = buffer_for_window(MODEL_SETTINGS_XML.len());
        assert!(buf.len() < json.len());
        let parts = read_into(&bed_options(), &mut buf, &bytes, chunk.min(bytes.len()))
            .unwrap_or_else(|e| panic!("chunk {chunk}: {e:?}"));
        assert_eq!(
            parts.project.as_ref().map(|p| p.bed),
            Some(Some(BedType::CoolPlate)),
            "{chunk}"
        );
        assert_eq!(parts.used, MODEL_SETTINGS_XML.len(), "{chunk}");
        let span = parts.model_settings.clone().unwrap();
        assert_eq!(&buf[span], MODEL_SETTINGS_XML.as_bytes(), "{chunk}");
    }
}

#[test]
fn test_project_settings_window_is_released_for_the_members_after_it() {
    let json = big_project_settings();
    let bytes = archive(&[
        M::new(PROJECT_SETTINGS_MEMBER, ZIP_METHOD_DEFLATE, json.as_bytes()),
        M::new(
            MODEL_SETTINGS_MEMBER,
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::target(ZIP_METHOD_DEFLATE),
    ]);
    let options = bed_options().slice_info();
    // Only the window's worth: the two kept members reuse its space.
    let mut buf = buffer_for_window(0);
    let parts = read_into(&options, &mut buf, &bytes, 33).unwrap();
    assert_eq!(
        parts.project.as_ref().map(|p| p.bed),
        Some(Some(BedType::CoolPlate))
    );
    assert_eq!(parts.model_settings, Some(0..MODEL_SETTINGS_XML.len()));
    let slice_info = parts.slice_info.clone().unwrap();
    assert_eq!(slice_info.start, MODEL_SETTINGS_XML.len());
    assert_eq!(&buf[slice_info], XML.as_bytes());
}

#[test]
fn test_project_settings_needs_its_window_in_the_buffer() {
    let bytes = archive(&[
        M::new(
            MODEL_SETTINGS_MEMBER,
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::new(
            PROJECT_SETTINGS_MEMBER,
            ZIP_METHOD_DEFLATE,
            PROJECT_SETTINGS_JSON.as_bytes(),
        ),
    ]);
    // One byte short of the window beside what is kept.
    let mut buf = buffer_for_window(MODEL_SETTINGS_XML.len() - 1);
    let result = read_into(&bed_options(), &mut buf, &bytes, 4096);
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m))
            if m.contains("Metadata/project_settings.config") && m.contains("32 KiB")),
        "{result:?}"
    );
    // A VecArena grows for it, and gives it back.
    let mut stream = ProjectStream::new(&bed_options(), VecArena::unbounded());
    assert_eq!(stream.feed(&bytes).unwrap(), Flow::Done);
    let kept = finish(stream).unwrap();
    assert_eq!(
        kept.parts.project.as_ref().map(|p| p.bed),
        Some(Some(BedType::TexturedPeiPlate))
    );
    assert_eq!(kept.bytes.len(), MODEL_SETTINGS_XML.len());
}

#[test]
fn test_project_settings_integrity_is_still_checked() {
    let json = big_project_settings();
    for bit3 in [true, false] {
        let mut bad = M::new(PROJECT_SETTINGS_MEMBER, ZIP_METHOD_DEFLATE, json.as_bytes());
        bad.bad_crc = true;
        bad.bit3 = bit3;
        let bytes = archive(&[bad]);
        for chunk in [1, 4096] {
            let mut buf = buffer_for_window(0);
            let result = read_into(&bed_options(), &mut buf, &bytes, chunk);
            assert!(
                matches!(&result, Err(Error::InvalidProjectFile(_))),
                "bit3 {bit3}, chunk {chunk}: {result:?}"
            );
        }
    }
    // A stored member too, with and without a descriptor.
    for bit3 in [true, false] {
        let mut bad = M::new(
            PROJECT_SETTINGS_MEMBER,
            ZIP_METHOD_STORED,
            PROJECT_SETTINGS_JSON.as_bytes(),
        );
        bad.bad_crc = true;
        bad.bit3 = bit3;
        let mut buf = vec![0; 16];
        let result = read_into(&bed_options(), &mut buf, &archive(&[bad]), 5);
        assert!(
            matches!(&result, Err(Error::InvalidProjectFile(_))),
            "stored, bit3 {bit3}: {result:?}"
        );
    }
}

#[test]
fn test_project_settings_stored_needs_no_window() {
    for bit3 in [true, false] {
        let mut stored = M::new(
            PROJECT_SETTINGS_MEMBER,
            ZIP_METHOD_STORED,
            PROJECT_SETTINGS_JSON.as_bytes(),
        );
        stored.bit3 = bit3;
        let bytes = archive(&[stored]);
        for chunk in [1, 4096] {
            let mut buf = vec![0; 4];
            let parts = read_into(&bed_options(), &mut buf, &bytes, chunk).unwrap();
            assert_eq!(
                parts.project.as_ref().map(|p| p.bed),
                Some(Some(BedType::TexturedPeiPlate)),
                "bit3 {bit3}, chunk {chunk}"
            );
            assert_eq!(parts.used, 0);
        }
    }
}

#[test]
fn test_project_settings_over_its_cap_is_refused() {
    let json = big_project_settings();
    let bytes = archive(&[M::new(
        PROJECT_SETTINGS_MEMBER,
        ZIP_METHOD_DEFLATE,
        json.as_bytes(),
    )]);
    let mut buf = buffer_for_window(0);
    let mut stream =
        ProjectStream::with_caps(&bed_options(), caps(50_000), SliceArena::new(&mut buf));
    let result = bytes
        .chunks(4096)
        .try_for_each(|c| stream.feed(c).map(drop));
    assert!(
        matches!(&result, Err(Error::InvalidProjectFile(m)) if m.contains("50 000-byte limit")),
        "{result:?}"
    );
}

#[test]
fn test_print_dialog_image_kinds() {
    let dialog = dialog_archive();
    let none = ProjectReadOptions::print_dialog().images(PlateSelection::All, ImageKinds::NONE);
    let (_, stream) = run(&none, &dialog.bytes, 4096);
    let (parts, _) = stream.finish().unwrap();
    assert!(parts.images.is_empty());
    assert!(parts.slice_info.is_some());
    let plate = ProjectReadOptions::print_dialog().images(PlateSelection::All, ImageKinds::PLATE);
    let (_, stream) = run(&plate, &dialog.bytes, 4096);
    let (parts, _) = stream.finish().unwrap();
    let kinds: Vec<_> = parts.images.iter().map(|(p, k, _)| (*p, *k)).collect();
    assert_eq!(kinds, vec![(1, ImageKind::Plate), (2, ImageKind::Plate)]);
}

// ---- What the over-buffer messages say ----

/// The error a stream over a `total`-byte buffer gives for `bytes`.
fn refused(options: &ProjectReadOptions, total: usize, bytes: &[u8]) -> String {
    let mut buf = vec![0; total];
    match read_into(options, &mut buf, bytes, 64) {
        Err(Error::InvalidArgument(message)) => message.to_string(),
        other => panic!("expected InvalidArgument, got {other:?}"),
    }
}

#[test]
fn test_over_buffer_messages_name_the_part_how_it_is_held_and_the_room() {
    let png = noise(500);
    let images = ProjectReadOptions::default().images(PlateSelection::All, ImageKinds::PLATE);
    let first = noise(767);
    // 1000-byte buffer, 767 taken by plate 1: 233 left. A header with sizes names the part's size.
    let mut one = M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &first);
    one.bit3 = false;
    let mut sized = M::new("Metadata/plate_2.png", ZIP_METHOD_STORED, &png);
    sized.bit3 = false;
    assert_eq!(
        refused(&images, 1000, &archive(&[one, sized])),
        "Metadata/plate_2.png (stored, 500 bytes) doesn't fit: 233 of the 1 000-byte buffer are left"
    );
    // Flag bit 3: the size isn't known when the part starts.
    let mut one = M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &first);
    one.bit3 = false;
    let unsized_png = M::new("Metadata/plate_2.png", ZIP_METHOD_STORED, &png);
    assert_eq!(
        refused(&images, 1000, &archive(&[one, unsized_png])),
        "Metadata/plate_2.png (stored) doesn't fit: 233 of the 1 000-byte buffer are left"
    );
}

#[test]
fn test_over_buffer_messages_for_an_inflated_member() {
    let big = "<config>".to_owned() + &"x".repeat(5000) + "</config>";
    let first = noise(767);
    let one = || {
        let mut one = M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, &first);
        one.bit3 = false;
        one
    };
    let options = ProjectReadOptions::default()
        .images(PlateSelection::All, ImageKinds::PLATE)
        .slice_info();
    // Unknown final size: only the room left is known.
    let unsized_member = M::new(SLICE_INFO_MEMBER, ZIP_METHOD_DEFLATE, big.as_bytes());
    assert_eq!(
        refused(&options, 1000, &archive(&[one(), unsized_member])),
        "Metadata/slice_info.config inflates past the 233 bytes left of the 1 000-byte buffer"
    );
    // The header gives the size.
    let mut sized_member = M::new(SLICE_INFO_MEMBER, ZIP_METHOD_DEFLATE, big.as_bytes());
    sized_member.bit3 = false;
    assert_eq!(
        refused(&options, 1000, &archive(&[one(), sized_member])),
        "Metadata/slice_info.config (inflated, 5 017 bytes) doesn't fit: 233 of the 1 000-byte buffer are left"
    );
}

// ---- The front answers a single-plate file (#770) ----

/// `project_settings.config` as both slicers write the keys the front read takes.
const FRONT_PROJECT: &str = "{\n\t\"curr_bed_type\": \"Cool Plate\",\n\t\
    \"filament_colour\": [\n\t\t\"#BCBCBC\",\n\t\t\"#FFFB5E\"\n\t],\n\t\
    \"filament_ids\": [\n\t\t\"GFA00\",\n\t\t\"GFG01\"\n\t],\n\t\
    \"filament_is_support\": [\n\t\t\"0\",\n\t\t\"0\"\n\t],\n\t\
    \"filament_type\": [\n\t\t\"PLA\",\n\t\t\"PETG\"\n\t],\n\t\
    \"machine_start_gcode\": \";\\\"printer_model\\\"\\nM17\",\n\t\
    \"printer_model\": \"Bambu Lab P1S\"\n}";

/// A one-plate export of plate 3 that prints project filament 1 (0-based), with `printer_model` set to `model`.
fn front_archive(model: &str, plate_ids: &str) -> (Vec<u8>, usize) {
    plates_archive(model, plate_ids, &[3])
}

/// [`front_archive`] with a `.gcode.md5` for each of `plates` (G-code for the first).
fn plates_archive(model: &str, plate_ids: &str, plates: &[u32]) -> (Vec<u8>, usize) {
    let project = FRONT_PROJECT.replace("Bambu Lab P1S", model);
    let plate_json = format!(
        "{{\"bbox_all\":[1,2,3,4],\"bbox_objects\":[{{\"id\":7,\"name\":\"filament_ids\"}}],\
         \"bed_type\":\"hot_plate\",\"filament_colors\":[\"#FFFB5E\"],\
         \"filament_ids\":{plate_ids},\"first_extruder\":0,\"nozzle_diameter\":0.4000000059604645,\
         \"version\":2}}"
    );
    let gcode = noise(5000);
    let mut bytes = Vec::new();
    for m in [
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new(
            "Metadata/plate_3.json",
            ZIP_METHOD_DEFLATE,
            plate_json.as_bytes(),
        ),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new(
            "Metadata/project_settings.config",
            ZIP_METHOD_DEFLATE,
            project.as_bytes(),
        ),
    ] {
        entry(&mut bytes, &m);
    }
    for plate in plates {
        let name = format!("Metadata/plate_{plate}.gcode.md5");
        entry(
            &mut bytes,
            &M::new(&name, ZIP_METHOD_STORED, b"0123456789abcdef"),
        );
    }
    let gcode_name_end = bytes.len() + 30 + "Metadata/plate_3.gcode".len();
    for m in [
        M::new("Metadata/plate_3.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new(
            "Metadata/model_settings.config",
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::target(ZIP_METHOD_DEFLATE),
    ] {
        entry(&mut bytes, &m);
    }
    bytes.extend_from_slice(b"PK\x01\x02");
    bytes.extend_from_slice(&[0; 42]);
    bytes.extend_from_slice(b"PK\x05\x06");
    bytes.extend_from_slice(&[0; 18]);
    (bytes, gcode_name_end)
}

/// Reads `bytes` with `options` in `chunk`-byte pieces into a [`ProjectRead`], with how much was fed.
fn front_read(
    options: &ProjectReadOptions,
    bytes: &[u8],
    chunk: usize,
) -> (usize, crate::ftps::project::ProjectRead<'static>) {
    let (fed, stream) = run(options, bytes, chunk);
    let (parts, arena) = stream.finish().unwrap();
    let read = crate::ftps::project::ProjectRead::from_parts(options, parts, arena).unwrap();
    (fed, read)
}

#[test]
fn test_print_dialog_of_a_single_plate_file_stops_at_the_first_gcode() {
    let (bytes, gcode_name_end) = front_archive("Bambu Lab P1S", "[1]");
    for chunk in [1, 7, 4096] {
        let (fed, read) = front_read(&ProjectReadOptions::print_dialog(), &bytes, chunk);
        assert!(fed < gcode_name_end + chunk, "chunk {chunk}: {fed}");
        if chunk == 1 {
            assert_eq!(fed, gcode_name_end);
        }
        assert_eq!(read.gcode_plates, Some(vec![3]));
        assert_eq!(read.slice_info_text(), None, "chunk {chunk}");
        assert_eq!(read.sliced_for().unwrap().as_deref(), Some("C12"));
        let plate = read.plate_filaments(3).unwrap();
        assert_eq!(plate.plate, 3);
        assert_eq!(plate.printer_model_id.as_deref(), Some("C12"));
        let [filament] = plate.filaments.as_slice() else {
            panic!("{plate:?}");
        };
        // 0-based 1 in the front is slice_info.config's 1-based 2.
        assert_eq!(filament.id, 2);
        assert_eq!(filament.filament_type, "PETG");
        assert_eq!(filament.color, "#FFFB5E");
        assert_eq!(filament.tray_info_idx, "GFG01");
        assert_eq!(filament.nozzle_diameter, Some(0.4));
        assert!(plate.filament_maps.is_none() && plate.nozzles.is_empty());
        // The plate's own record, not the project's Cool Plate.
        assert_eq!(read.bed_type(3), Some(BedType::HighTempPlate));
        assert!(matches!(
            read.plate_filaments(1),
            Err(Error::InvalidArgument(_))
        ));
    }
}

#[test]
fn test_front_that_cannot_answer_reads_on_to_slice_info() {
    let dialog = ProjectReadOptions::print_dialog();
    // A model name no row carries: the model comes from slice_info.config (N7 in XML).
    let (bytes, gcode_name_end) = front_archive("Some Other Printer", "[1]");
    let (fed, read) = front_read(&ProjectReadOptions::default().sliced_for(), &bytes, 1);
    assert!(fed > gcode_name_end, "{fed}");
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some("N7"));
    // A filament named twice is the exporter's merged list: not trusted.
    let (bytes, gcode_name_end) = front_archive("Bambu Lab P1S", "[1,1]");
    let (fed, read) = front_read(&dialog, &bytes, 1);
    assert!(fed > gcode_name_end, "{fed}");
    assert!(read.slice_info_text().is_some());
    // A printer with more than one nozzle needs slice_info.config's nozzle data.
    let (bytes, gcode_name_end) = front_archive("Bambu Lab P1S", "[1]");
    let multi = ProjectReadOptions {
        multi_nozzle: true,
        ..dialog.clone()
    };
    let (fed, read) = front_read(&multi, &bytes, 1);
    assert!(fed > gcode_name_end, "{fed}");
    assert!(read.slice_info_text().is_some());
    // A project that names no model at all reads on too.
    let two_plates = dialog_archive();
    let (fed, read) = front_read(
        &ProjectReadOptions::default().sliced_for(),
        &two_plates.bytes,
        1,
    );
    assert!(fed > two_plates.gcode_name_end, "{fed}");
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some("N7"));
}

#[test]
fn test_sliced_for_alone_stops_at_the_first_gcode_of_a_multi_plate_file() {
    let (bytes, gcode_name_end) = plates_archive("Bambu Lab X1 Carbon", "[1]", &[3, 4]);
    let (fed, read) = front_read(&ProjectReadOptions::default().sliced_for(), &bytes, 1);
    assert_eq!(fed, gcode_name_end);
    assert_eq!(read.sliced_for().unwrap().as_deref(), Some("BL-P001"));
    assert!(read.slice_info_text().is_none());
    // The filaments of a file with two plates come from slice_info.config.
    let (fed, read) = front_read(&ProjectReadOptions::print_dialog(), &bytes, 1);
    assert!(fed > gcode_name_end, "{fed}");
    assert_eq!(read.gcode_plates, Some(vec![3, 4]));
    assert!(read.slice_info_text().is_some());
}

/// `slice_info.config` of a project saved unsliced: a header and no plate (#769).
const UNSLICED_XML: &str = "<config>\n  <header>\n    <header_item key=\"X-BBL-Client-Type\" value=\"slicer\"/>\n  </header>\n</config>\n";

/// Appends a central directory record and an end record.
fn close(bytes: &mut Vec<u8>) {
    bytes.extend_from_slice(b"PK\x01\x02");
    bytes.extend_from_slice(&[0; 42]);
    bytes.extend_from_slice(b"PK\x05\x06");
    bytes.extend_from_slice(&[0; 18]);
}

/// Where the local header of the entry named `name` ends, its name included.
fn name_end(bytes: &[u8], name: &str) -> usize {
    bytes
        .windows(name.len())
        .position(|w| w == name.as_bytes())
        .expect("entry")
        + name.len()
}

/// An unsliced project as `_save_model_to_file` writes it: meshes, settings, then the members after the G-code step, ending with attached files.
fn unsliced_project() -> Vec<u8> {
    let mesh = noise(5000);
    let attachment = noise(20_000);
    let mut bytes = Vec::new();
    for m in [
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("Metadata/plate_1.png", ZIP_METHOD_STORED, b"png"),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new("3D/_rels/3dmodel.model.rels", ZIP_METHOD_DEFLATE, b"<r/>"),
        M::new("3D/Objects/object_1.model", ZIP_METHOD_DEFLATE, &mesh),
        M::new(
            "Metadata/project_settings.config",
            ZIP_METHOD_DEFLATE,
            FRONT_PROJECT.as_bytes(),
        ),
        M::new(
            "Metadata/model_settings.config",
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::new(
            SLICE_INFO_MEMBER,
            ZIP_METHOD_DEFLATE,
            UNSLICED_XML.as_bytes(),
        ),
        M::new("Metadata/filament_sequence.json", ZIP_METHOD_DEFLATE, b"{}"),
        M::new(
            "Auxiliaries/Model Pictures/photo.jpg",
            ZIP_METHOD_STORED,
            &attachment,
        ),
        M::new("_rels/.rels", ZIP_METHOD_DEFLATE, b"<r/>"),
    ] {
        entry(&mut bytes, &m);
    }
    close(&mut bytes);
    bytes
}

#[test]
fn test_unsliced_project_settles_the_gcode_list_after_the_gcode_step() {
    let bytes = unsliced_project();
    let settings_end = name_end(&bytes, "Metadata/model_settings.config");
    let attachment_at = name_end(&bytes, "Auxiliaries/");
    for chunk in [1, 7, 4096] {
        // The list alone settles at the first member written after the G-code step.
        let options = ProjectReadOptions::default().gcode_plates();
        let (fed, read) = front_read(&options, &bytes, chunk);
        assert!(fed < settings_end + chunk, "chunk {chunk}: {fed}");
        assert_eq!(read.gcode_plates, Some(vec![]));
        // With the model: the front names a P1S, but a file with no G-code is unsliced, so
        // the read goes on to slice_info.config and stops before the attached files.
        let options = ProjectReadOptions::default().gcode_plates().sliced_for();
        let (fed, read) = front_read(&options, &bytes, chunk);
        assert!(fed < attachment_at + chunk, "chunk {chunk}: {fed}");
        assert_eq!(read.gcode_plates, Some(vec![]));
        let sliced_for = read.sliced_for();
        assert!(
            matches!(sliced_for, Err(Error::NotSliced(_))),
            "chunk {chunk}: {sliced_for:?}"
        );
    }
}

/// A three-plate file put together the way bambuddy's `merge_plate_3mfs` writes it with Python's `zipfile` (`bit3` as given): plate 1's archive whole, then plates 2 and 3's G-code appended.
fn merged_archive(bit3: bool) -> Vec<u8> {
    let gcode = noise(3000);
    let md5 = b"0123456789abcdef";
    let mut bytes = Vec::new();
    for mut m in [
        M::new("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
        M::new("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
        M::new(
            "Metadata/project_settings.config",
            ZIP_METHOD_DEFLATE,
            FRONT_PROJECT.as_bytes(),
        ),
        M::new("Metadata/plate_1.gcode.md5", ZIP_METHOD_STORED, md5),
        M::new("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new(
            "Metadata/model_settings.config",
            ZIP_METHOD_DEFLATE,
            MODEL_SETTINGS_XML.as_bytes(),
        ),
        M::target(ZIP_METHOD_DEFLATE),
        M::new("_rels/.rels", ZIP_METHOD_DEFLATE, b"<r/>"),
        M::new("Metadata/plate_2.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new("Metadata/plate_2.gcode.md5", ZIP_METHOD_STORED, md5),
        M::new("Metadata/plate_3.gcode", ZIP_METHOD_DEFLATE, &gcode),
        M::new("Metadata/plate_3.gcode.md5", ZIP_METHOD_STORED, md5),
    ] {
        m.bit3 = bit3;
        entry(&mut bytes, &m);
    }
    close(&mut bytes);
    bytes
}

#[test]
fn test_rewritten_file_lists_every_plate_up_to_the_central_directory() {
    let bytes = merged_archive(false);
    let last_at = name_end(&bytes, "Metadata/plate_3.gcode.md5");
    for chunk in [1, 7, 4096] {
        let options = ProjectReadOptions::default().gcode_plates();
        let (fed, read) = front_read(&options, &bytes, chunk);
        assert!(fed > last_at, "chunk {chunk}: {fed}");
        assert_eq!(read.gcode_plates, Some(vec![1, 2, 3]), "chunk {chunk}");
        // The front's answers don't count: the model is slice_info.config's N7, not the
        // project's P1S, and the filaments come from slice_info.config too.
        let (_, read) = front_read(&ProjectReadOptions::print_dialog(), &bytes, chunk);
        assert_eq!(read.gcode_plates, Some(vec![1, 2, 3]), "chunk {chunk}");
        assert_eq!(read.sliced_for().unwrap().as_deref(), Some("N7"));
        assert!(read.slice_info_text().is_some(), "chunk {chunk}");
    }
    // The same order with every entry in the slicers' shape reads as the slicers' file: the
    // flag is what tells a rewritten file apart.
    let bytes = merged_archive(true);
    let (_, read) = front_read(&ProjectReadOptions::default().gcode_plates(), &bytes, 4096);
    assert_eq!(read.gcode_plates, Some(vec![1]));
}
