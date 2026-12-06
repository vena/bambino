#[cfg(not(feature = "std"))]
use alloc::string::String;
#[cfg(not(feature = "std"))]
use alloc::vec;
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::super::parse_sliced_for;
use super::*;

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

/// Feeds `bytes` in `chunk`-sized pieces, as a download would, into a buffer of `cap` bytes.
fn read(bytes: &[u8], chunk: usize, cap: usize) -> Result<Vec<u8>, Error> {
    let mut buf = vec![0u8; cap];
    let mut stream = SliceInfoStream::new(FixedOutput::new(&mut buf));
    for piece in bytes.chunks(chunk) {
        if stream.feed(piece)? == Flow::Done {
            break;
        }
    }
    let (_, len) = stream.finish()?;
    Ok(buf[..len].to_vec())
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
    let mut buf = vec![0u8; 4096];
    let mut stream = SliceInfoStream::new(FixedOutput::new(&mut buf));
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
            matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("no Metadata/slice_info.config")),
            "chunk {chunk}: {result:?}"
        );
    }
    // An archive with no entries is just the end record.
    let mut empty = b"PK\x05\x06".to_vec();
    empty.extend_from_slice(&[0; 18]);
    assert!(matches!(
        read(&empty, 5, 64),
        Err(Error::InvalidArgument(_))
    ));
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
            matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("more than the output's 1000")),
            "{result:?}"
        );
    }
    // With its size in the header, the message names it, before any of the member is read.
    target.bit3 = false;
    let result = read(&archive(&[target]), 4096, 1000);
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("5017") && m.contains("1000")),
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
        assert!(matches!(short, Err(Error::InvalidArgument(_))), "{short:?}");
    }
}

#[test]
fn test_stream_refuses_a_failed_crc_size_or_inflate() {
    let mut bad = M::target(ZIP_METHOD_DEFLATE);
    bad.bad_crc = true;
    for chunk in [1, 4096] {
        assert!(matches!(
            read(&archive(&[target_clone(&bad)]), chunk, 4096),
            Err(Error::ProtocolViolation(_))
        ));
    }
    let mut bad_stored = M::target(ZIP_METHOD_STORED);
    bad_stored.bad_crc = true;
    assert!(matches!(
        read(&archive(&[target_clone(&bad_stored)]), 4096, 4096),
        Err(Error::ProtocolViolation(_))
    ));
    bad_stored.bit3 = false;
    assert!(matches!(
        read(&archive(&[bad_stored]), 4096, 4096),
        Err(Error::ProtocolViolation(_))
    ));
    bad.bit3 = false;
    assert!(matches!(
        read(&archive(&[bad]), 4096, 4096),
        Err(Error::ProtocolViolation(_))
    ));
    // Corrupt deflate data.
    let mut bytes = archive(&[M::target(ZIP_METHOD_DEFLATE)]);
    let at = 30 + SLICE_INFO_MEMBER.len();
    bytes[at] = 0xFF;
    bytes[at + 1] = 0xFF;
    assert!(matches!(
        read(&bytes, 4096, 4096),
        Err(Error::ProtocolViolation(_))
    ));
}

#[test]
fn test_stream_refuses_what_it_cannot_follow() {
    // Not a ZIP.
    assert!(matches!(
        read(b"this is not an archive at all", 4, 64),
        Err(Error::ProtocolViolation(_))
    ));
    // An unknown method on the target.
    let mut odd = M::target(ZIP_METHOD_STORED);
    odd.method = 14;
    assert!(matches!(
        read(&archive(&[odd]), 4096, 4096),
        Err(Error::ProtocolViolation(_))
    ));
    // The transfer ends inside the archive.
    let bytes = archive(&[
        M::new("a.bin", ZIP_METHOD_STORED, &noise(400)),
        M::target(ZIP_METHOD_DEFLATE),
    ]);
    for cut in [10, 100, 300, 460] {
        let result = read(&bytes[..cut], 16, 4096);
        assert!(
            matches!(&result, Err(Error::ProtocolViolation(_))),
            "cut {cut}: {result:?}"
        );
    }
}

#[test]
fn test_capped_vec_grows_to_the_members_real_size() {
    let mut target = M::target(ZIP_METHOD_DEFLATE);
    target.bit3 = false;
    let bytes = archive(&[target]);
    let mut stream = SliceInfoStream::new(CappedVec::new(1 << 20));
    assert_eq!(stream.feed(&bytes).unwrap(), Flow::Done);
    let (out, len) = stream.finish().unwrap();
    // The header's size sized it exactly: nothing was reserved past what the member needed.
    let vec = out.into_vec();
    assert_eq!(len, XML.len());
    assert_eq!(vec.len(), XML.len());
    assert_eq!(vec, XML.as_bytes());

    // Without a size in the header it grows in steps and is cut to length by the caller.
    let mut stream = SliceInfoStream::new(CappedVec::new(1 << 20));
    for piece in archive(&[M::target(ZIP_METHOD_DEFLATE)]).chunks(9) {
        stream.feed(piece).unwrap();
    }
    let (out, len) = stream.finish().unwrap();
    let mut vec = out.into_vec();
    assert!(vec.len() < 2 * OUTPUT_GROW_STEP);
    vec.truncate(len);
    assert_eq!(vec, XML.as_bytes());

    // Past the cap.
    let big = "y".repeat(3000);
    let bytes = archive(&[M::new(
        SLICE_INFO_MEMBER,
        ZIP_METHOD_DEFLATE,
        big.as_bytes(),
    )]);
    let mut stream = SliceInfoStream::new(CappedVec::new(1000));
    let result = bytes.chunks(64).try_for_each(|c| stream.feed(c).map(drop));
    assert!(
        matches!(result, Err(Error::InvalidArgument(_))),
        "{result:?}"
    );
}

#[test]
fn test_sink_reports_completion_as_a_stop() {
    let bytes = archive(&[M::target(ZIP_METHOD_DEFLATE)]);
    let mut buf = vec![0u8; 4096];
    let mut stream = SliceInfoStream::new(FixedOutput::new(&mut buf));
    let result = stream.sink(&bytes);
    assert!(result.is_err() && stream.is_complete(), "{result:?}");
    let text: String = String::from_utf8(buf[..XML.len()].to_vec()).unwrap();
    assert_eq!(text, XML);
}
