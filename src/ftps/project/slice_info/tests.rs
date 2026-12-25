#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::*;
use crate::ftps::project::{
    ImageKinds, PlateSelection, ProjectRead, ProjectReadOptions, VecArena, read_project,
    read_project_with_progress,
};
use crate::mqtt::BedType;
use core::ops::ControlFlow;

const XML: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<config>
  <!-- written by the slicer -->
  <header>
    <header_item key="X-BBL-Client-Type" value="slicer"/>
  </header>
  <plate>
    <metadata key="index" value="1"/>
    <metadata key="filament_maps" value="1 1 1"/>
    <object identify_id="5" name="Cube &amp; co &gt; x" skipped="false" />
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF" used_m="1.0" used_g="3.0" group_id="0" />
    <filament id="3" tray_info_idx="" type="PETG" color="#FF0000" used_m="2.0" used_g="6.0" group_id="0"/>
    <mixed_filament id="5" type="PLA" color="#000000" components="1,2"/>
  </plate>
  <plate>
    <metadata key="index" value="2"/>
    <metadata key="filament_maps" value="2 1 2 2"/>
    <filament id="2" tray_info_idx="GFB&amp;1" type='PA-CF' color="#00FF00FF" />
    <filament id="4" tray_info_idx="GFL99" type="PLA &quot;Silk&quot;" color="#0000FF" />
  </plate>
</config>
"##;

#[test]
fn test_parse_single_nozzle_plate() {
    let plate = parse_slice_info(XML, 1).expect("plate 1");
    assert_eq!(plate.plate, 1);
    assert_eq!(plate.filament_maps.as_deref(), Some(&[1, 1, 1][..]));
    assert_eq!(plate.filaments.len(), 2, "mixed_filament is not a filament");
    assert_eq!(
        plate.filaments[0],
        PlateFilament {
            id: 1,
            filament_type: "PLA".into(),
            color: "#FFFFFF".into(),
            tray_info_idx: "GFA00".into(),
            nozzle_diameter: None,
            nozzle_volume_type: None,
            nozzle_groups: Vec::from([0]),
        }
    );
    // ids stay 1-based and gaps stay gaps: filament 2 isn't used on this plate.
    assert_eq!(plate.filaments[1].id, 3);
    assert_eq!(plate.filaments[1].tray_info_idx, "");
}

#[test]
fn test_parse_dual_nozzle_plate_and_unescape() {
    let plate = parse_slice_info(XML, 2).expect("plate 2");
    assert_eq!(plate.filament_maps.as_deref(), Some(&[2, 1, 2, 2][..]));
    assert_eq!(plate.extruder_of(2), Some(1));
    assert!(plate.is_deputy(2) && !plate.is_deputy(1));
    assert_eq!(plate.extruder_of(0), None);
    assert_eq!(plate.extruder_of(5), None);
    assert_eq!(plate.filaments[0].tray_info_idx, "GFB&1");
    assert_eq!(plate.filaments[0].filament_type, "PA-CF");
    assert_eq!(plate.filaments[0].color, "#00FF00FF");
    assert_eq!(plate.filaments[1].filament_type, "PLA \"Silk\"");
}

#[test]
fn test_parse_missing_plate_is_an_argument_error() {
    let result = parse_slice_info(XML, 3);
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("[1, 2]")),
        "{result:?}"
    );
    // An unsliced project (a header and no plate, as OrcaSlicer 2.4.2 saves one) is NotSliced.
    let unsliced = "<config><header><header_item key=\"X-BBL-Client-Type\" value=\"slicer\"/></header></config>";
    let result = parse_slice_info(unsliced, 1);
    assert!(
        matches!(&result, Err(Error::NotSliced(m)) if m.contains("unsliced")),
        "{result:?}"
    );
    // A plate with the right number but no closing tag is a damaged file, not an unsliced one.
    let open = "<config><plate><metadata key=\"index\" value=\"1\"/>";
    let result = parse_slice_info(open, 1);
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
    let result = parse_sliced_for(open);
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
}

#[test]
fn test_self_closing_plate_opens_nothing() {
    // A `<plate/>` has no closing tag. Tags after it, outside any plate, must not attach to
    // it: here a non-numeric index and an id-less filament would each be a hard error if they
    // were read as plate content.
    let xml = r##"<config>
        <plate><metadata key="index" value="1"/>
          <filament id="1" type="PLA" color="#FFFFFF"/></plate>
        <plate/>
        <metadata key="index" value="x"/>
        <filament type="PETG" color="#000000"/>
    </config>"##;
    let plate = parse_slice_info(xml, 1).expect("plate 1");
    assert_eq!(plate.plate, 1);
    assert_eq!(plate.filaments.len(), 1);
    assert_eq!(plate.filaments[0].filament_type, "PLA");
}

#[test]
fn test_self_closing_plate_between_plates_is_harmless() {
    let xml = r##"<config>
        <plate><metadata key="index" value="1"/>
          <filament id="1" type="PLA" color="#FFFFFF"/></plate>
        <plate />
        <plate><metadata key="index" value="2"/>
          <filament id="2" type="PETG" color="#000000"/></plate>
    </config>"##;
    assert_eq!(
        parse_slice_info(xml, 1).expect("plate 1").filaments.len(),
        1
    );
    let two = parse_slice_info(xml, 2).expect("plate 2");
    assert_eq!(two.plate, 2);
    assert_eq!(two.filaments[0].id, 2);
}

#[test]
fn test_parse_without_filament_maps_has_none() {
    let xml = r##"<config><plate><metadata key="index" value="1"/>
        <metadata key="filament_maps" value=""/>
        <filament id="1" type="PLA" color="#FFFFFF"/></plate></config>"##;
    let plate = parse_slice_info(xml, 1).expect("plate");
    assert_eq!(plate.filament_maps, None);
    assert_eq!(plate.filaments[0].tray_info_idx, "");
}

#[test]
fn test_parse_refuses_malformed_markup() {
    for bad in [
        r#"<config><plate><metadata key="index" value="1"/><filament id="0" type="PLA"/></plate></config>"#,
        r#"<config><plate><metadata key="index" value="1"/><filament type="PLA"/></plate></config>"#,
        r#"<config><plate><metadata key="index" value="1"/><metadata key="filament_maps" value="1 x"/></plate></config>"#,
        r#"<config><plate><metadata key="index" value="x"/></plate></config>"#,
        r#"<config><plate><filament id="1" type="PLA></plate></config>"#,
        r#"<config><plate><filament id=1/></plate></config>"#,
    ] {
        let result = parse_slice_info(bad, 1);
        assert!(
            matches!(result, Err(Error::InvalidProjectFile(_))),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn test_attribute_errors_name_the_member_they_are_in() {
    // The last pairs its `'`s for the tag's end while its `"` stays open as an attribute.
    for bad in ["key", "key=plater_id", "a' b=\"'"] {
        let text = format!("<plate><metadata {bad}/></plate>");
        let result = parse_plate_bed_overrides(&text);
        assert!(
            matches!(&result, Err(Error::InvalidProjectFile(m))
                if m.starts_with("Metadata/model_settings.config has an")),
            "{bad}: {result:?}"
        );
    }
}

#[test]
fn test_unescape_keeps_unknown_entities() {
    assert_eq!(unescape("a &amp;&lt;&gt;&quot;&apos; b"), "a &<>\"' b");
    assert_eq!(unescape("&#35;x & &amp"), "&#35;x & &amp");
}

/// Builds a ZIP the way the slicers do, flag bit 3 with zeroed local sizes, plus a central
/// directory and an end record carrying `comment`.
fn zip(members: &[(&str, u16, &[u8])], comment: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for &(name, method, raw) in members {
        let data = if method == ZIP_METHOD_DEFLATE {
            miniz_oxide::deflate::compress_to_vec(raw, 6)
        } else {
            raw.to_vec()
        };
        let crc = crc32(raw);
        let offset = out.len() as u32;
        out.extend_from_slice(b"PK\x03\x04");
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(&0x0808u16.to_le_bytes());
        out.extend_from_slice(&method.to_le_bytes());
        out.extend_from_slice(&[0; 4]);
        out.extend_from_slice(&[0; 12]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&data);
        out.extend_from_slice(b"PK\x07\x08");
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(raw.len() as u32).to_le_bytes());

        central.extend_from_slice(b"PK\x01\x02");
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&0x0808u16.to_le_bytes());
        central.extend_from_slice(&method.to_le_bytes());
        central.extend_from_slice(&[0; 4]);
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(raw.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0; 2 + 2 + 2 + 2 + 4]); // extra, comment, disk, attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(b"PK\x05\x06");
    out.extend_from_slice(&[0; 4]); // disk numbers
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&(comment.len() as u16).to_le_bytes());
    out.extend_from_slice(comment);
    out
}

/// A source that returns at most `chunk` bytes per read, as an SD card driver may.
struct Chunked<'a> {
    bytes: &'a [u8],
    chunk: usize,
}

impl UploadSource for Chunked<'_> {
    fn len(&self) -> u64 {
        self.bytes.len() as u64
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        let start = offset as usize;
        let n = buf.len().min(self.chunk).min(self.bytes.len() - start);
        buf[..n].copy_from_slice(&self.bytes[start..start + n]);
        Ok(n)
    }
}

/// The room the tests' reads get for what they keep.
const TEST_BUFFER: usize = 64 * 1024;

/// Plate `plate`'s filaments from the `.3mf` in `source`, through the public local `read_project`.
async fn read_plate_filaments(
    source: impl UploadSource,
    plate: u32,
) -> Result<PlateFilaments, Error> {
    let mut buf = vec![0u8; TEST_BUFFER];
    read_project(
        source,
        &ProjectReadOptions::default().plate_filaments(),
        &mut buf,
    )
    .await?
    .plate_filaments(plate)
}

/// The printer type id the `.3mf` in `source` was sliced for, through the public local `read_project`.
async fn read_sliced_for(source: impl UploadSource) -> Result<Option<String>, Error> {
    let mut buf = vec![0u8; TEST_BUFFER];
    read_project(
        source,
        &ProjectReadOptions::default().sliced_for(),
        &mut buf,
    )
    .await?
    .sliced_for()
}

/// Plate `plate`'s filament sequence from the `.3mf` in `source`, through the public local `read_project`.
async fn read_filament_sequence(source: impl UploadSource, plate: u32) -> Result<Vec<u32>, Error> {
    let mut buf = vec![0u8; TEST_BUFFER];
    read_project(
        source,
        &ProjectReadOptions::default().filament_sequence(),
        &mut buf,
    )
    .await?
    .filament_sequence(plate)
}

/// A `.3mf`-shaped archive: an image, the config member, then the model after it.
fn three_mf(method: u16, comment: &[u8]) -> Vec<u8> {
    zip(
        &[
            ("[Content_Types].xml", 8, b"<Types/>"),
            ("Metadata/plate_1.png", 0, b"\x89PNG not really"),
            ("Metadata/slice_info.config", method, XML.as_bytes()),
            ("Metadata/plate_1.gcode", 8, &[7u8; 5000]),
        ],
        comment,
    )
}

#[tokio::test]
async fn test_read_plate_filaments_from_a_deflated_or_stored_member() {
    for (label, method, plate_num, filament_count) in [
        ("deflated", ZIP_METHOD_DEFLATE, 2, None),
        ("stored", ZIP_METHOD_STORED, 1, Some(2)),
    ] {
        let file = three_mf(method, b"");
        let plate = read_plate_filaments(&file[..], plate_num)
            .await
            .expect(label);
        assert_eq!(plate, parse_slice_info(XML, plate_num).unwrap(), "{label}");
        if let Some(count) = filament_count {
            assert_eq!(plate.filaments.len(), count, "{label}");
        }
    }
}

#[tokio::test]
async fn test_read_plate_filaments_with_an_archive_comment_and_short_reads() {
    // A comment holding the end signature must not be taken for the end record.
    let comment = b"PK\x05\x06 not the record";
    let file = three_mf(ZIP_METHOD_DEFLATE, comment);
    for chunk in [1, 7, 4096] {
        let source = Chunked {
            bytes: &file,
            chunk,
        };
        let plate = read_plate_filaments(source, 1).await.expect("read");
        assert_eq!(
            plate.filament_maps.as_deref(),
            Some(&[1, 1, 1][..]),
            "{chunk}"
        );
    }
    // A caller's source passed as `&mut`.
    let mut source = &file[..];
    assert!(read_plate_filaments(&mut source, 1).await.is_ok());
}

#[tokio::test]
async fn test_read_plate_filaments_with_a_comment_past_the_first_window() {
    // The end record sits more than the first 4 KiB tail read from the end of the file.
    let comment = vec![b'x'; READ_WINDOW * 3];
    let file = three_mf(ZIP_METHOD_DEFLATE, &comment);
    let plate = read_plate_filaments(&file[..], 2).await.expect("read");
    assert_eq!(plate, parse_slice_info(XML, 2).unwrap());
}

#[tokio::test]
async fn test_read_plate_filaments_missing_plate_and_missing_member() {
    let file = three_mf(ZIP_METHOD_DEFLATE, b"");
    let result = read_plate_filaments(&file[..], 9).await;
    assert!(
        matches!(result, Err(Error::InvalidArgument(_))),
        "{result:?}"
    );

    let no_member = zip(&[("Metadata/plate_1.png", 0, b"x")], b"");
    let result = read_plate_filaments(&no_member[..], 1).await;
    assert!(matches!(result, Err(Error::NotSliced(_))), "{result:?}");
}

#[tokio::test]
async fn test_read_plate_filaments_refuses_bad_archives() {
    let file = three_mf(ZIP_METHOD_DEFLATE, b"");
    // Truncated: the end record is gone.
    for cut in [0, 10, file.len() - 1, file.len() / 2] {
        let result = read_plate_filaments(&file[..cut], 1).await;
        assert!(
            matches!(result, Err(Error::InvalidProjectFile(_))),
            "cut {cut}: {result:?}"
        );
    }
    // Not a ZIP at all.
    let junk = [0x5Au8; 300];
    let result = read_plate_filaments(&junk[..], 1).await;
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );

    // A corrupted deflate stream and a corrupted CRC.
    let mut bad = file.clone();
    let at = bad
        .windows(26)
        .position(|w| w == b"Metadata/slice_info.config")
        .unwrap()
        + 26;
    bad[at + 3] ^= 0xFF;
    let result = read_plate_filaments(&bad[..], 1).await;
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
    let stored = three_mf(ZIP_METHOD_STORED, b"");
    let mut bad = stored.clone();
    let at = bad.windows(5).position(|w| w == b"<?xml").unwrap();
    bad[at + 2] ^= 1;
    let result = read_plate_filaments(&bad[..], 1).await;
    assert!(
        matches!(result, Err(Error::InvalidProjectFile(_))),
        "{result:?}"
    );
}

#[tokio::test]
async fn test_read_plate_filaments_refuses_zip64_and_oversized_members() {
    let mut file = three_mf(ZIP_METHOD_DEFLATE, b"");
    // Zip64 marker in the end record's central directory offset (bytes 16..20 of the record).
    let eocd = file.len() - ZIP_EOCD_LEN;
    file[eocd + 16..eocd + 20].copy_from_slice(&[0xFF; 4]);
    let result = read_plate_filaments(&file[..], 1).await;
    match result {
        Err(Error::InvalidProjectFile(msg)) => assert!(msg.contains("Zip64"), "{msg}"),
        other => panic!("{other:?}"),
    }

    // A member claiming more than the cap is refused before it is read.
    let mut big = three_mf(ZIP_METHOD_STORED, b"");
    let name = b"Metadata/slice_info.config";
    let entry = big[..]
        .windows(46 + name.len())
        .position(|w| w.starts_with(b"PK\x01\x02") && &w[46..] == name)
        .unwrap();
    big[entry + 24..entry + 28].copy_from_slice(&(SLICE_INFO_MAX_BYTES as u32 + 1).to_le_bytes());
    let result = read_plate_filaments(&big[..], 1).await;
    match result {
        Err(Error::InvalidProjectFile(msg)) => assert!(msg.contains("cap"), "{msg}"),
        other => panic!("{other:?}"),
    }
}

fn model_xml(ids: &[&str]) -> String {
    let mut xml = String::from("<config>\n");
    for (i, id) in ids.iter().enumerate() {
        xml.push_str(&format!(
            "  <plate>\n    <metadata key=\"index\" value=\"{}\"/>\n    \
             <metadata key=\"printer_model_id\" value=\"{id}\"/>\n  </plate>\n",
            i + 1
        ));
    }
    xml.push_str("</config>\n");
    xml
}

#[test]
fn test_parse_reads_printer_model_id_and_empty_is_none() {
    let xml = model_xml(&["N2S", ""]);
    assert_eq!(
        parse_slice_info(&xml, 1)
            .unwrap()
            .printer_model_id
            .as_deref(),
        Some("N2S")
    );
    assert_eq!(parse_slice_info(&xml, 2).unwrap().printer_model_id, None);
    // A plate with no such metadata at all.
    assert_eq!(parse_slice_info(XML, 1).unwrap().printer_model_id, None);
}

#[test]
fn test_parse_sliced_for() {
    assert_eq!(
        parse_sliced_for(&model_xml(&["C12", "C12"]))
            .unwrap()
            .as_deref(),
        Some("C12")
    );
    assert_eq!(parse_sliced_for(&model_xml(&[""])).unwrap(), None);
    assert_eq!(parse_sliced_for(XML).unwrap(), None);
    let disagree = parse_sliced_for(&model_xml(&["C12", "N2S"]));
    assert!(
        matches!(disagree, Err(Error::InvalidProjectFile(_))),
        "{disagree:?}"
    );
    let mixed = parse_sliced_for(&model_xml(&["C12", ""]));
    assert!(
        matches!(mixed, Err(Error::InvalidProjectFile(_))),
        "{mixed:?}"
    );
    let unsliced = parse_sliced_for("<config><header/></config>");
    assert!(matches!(unsliced, Err(Error::NotSliced(_))), "{unsliced:?}");
}

#[tokio::test]
async fn test_read_sliced_for_from_a_zip() {
    let xml = model_xml(&["N2S"]);
    let file = zip(
        &[
            ("Metadata/plate_1.png", 0, b"x"),
            (
                "Metadata/slice_info.config",
                ZIP_METHOD_DEFLATE,
                xml.as_bytes(),
            ),
        ],
        b"",
    );
    assert_eq!(
        read_sliced_for(&file[..]).await.unwrap().as_deref(),
        Some("N2S")
    );
    let xml = model_xml(&["N2S", "C12"]);
    let file = zip(
        &[(
            "Metadata/slice_info.config",
            ZIP_METHOD_STORED,
            xml.as_bytes(),
        )],
        b"",
    );
    assert!(matches!(
        read_sliced_for(&file[..]).await,
        Err(Error::InvalidProjectFile(_))
    ));
    // An archive with no slice_info.config at all is an unsliced project too.
    let file = zip(&[("3D/3dmodel.model", ZIP_METHOD_STORED, b"x")], b"");
    let result = read_sliced_for(&file[..]).await;
    assert!(
        matches!(&result, Err(Error::NotSliced(m)) if m.contains("no Metadata/slice_info.config")),
        "{result:?}"
    );
    let result = read_plate_filaments(&file[..], 1).await;
    assert!(matches!(result, Err(Error::NotSliced(_))), "{result:?}");
}

/// Nozzle elements come after the filaments in one plate and before them in the other.
const NOZZLE_XML: &str = r##"<config>
  <plate>
    <metadata key="index" value="1"/>
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF" group_id="0,1" nozzle_diameter="0.8" volume_type="High Flow"/>
    <filament id="2" tray_info_idx="GFA00" type="PLA" color="#000000" group_id="1" nozzle_diameter="0.8" volume_type="High Flow"/>
    <filament id="3" tray_info_idx="GFA00" type="PLA" color="#000000" group_id="7" nozzle_diameter="0.6" volume_type="TPU285"/>
    <filament id="4" tray_info_idx="GFA00" type="PLA" color="#000000" group_id="" nozzle_diameter="0.0" volume_type=""/>
    <filament id="5" tray_info_idx="GFA00" type="PLA" color="#000000" group_id="2" nozzle_diameter="0.4"/>
    <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
    <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="High Flow"/>
    <nozzle id="2" extruder_id="2" nozzle_diameter="bad" volume_type="odd"/>
  </plate>
  <plate>
    <metadata key="index" value="2"/>
    <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
    <nozzle id="1" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF" group_id="0,1" nozzle_diameter="0.8" volume_type="High Flow"/>
  </plate>
</config>
"##;

#[test]
fn test_nozzle_info_resolves_from_the_groups() {
    let plate = parse_slice_info(NOZZLE_XML, 1).expect("plate 1");
    let nozzle = |i: usize| {
        (
            plate.filaments[i].nozzle_diameter,
            plate.filaments[i].nozzle_volume_type.as_deref(),
        )
    };
    // Groups 0 and 1: the smaller diameter, and Hybrid because the flows differ.
    assert_eq!(nozzle(0), (Some(0.4), Some("Hybrid")));
    // Group 1 alone: its nozzle, not the filament's own attributes.
    assert_eq!(nozzle(1), (Some(0.6), Some("High Flow")));
    // Group 7 names no nozzle: the filament's own attributes.
    assert_eq!(nozzle(2), (Some(0.6), Some("TPU285")));
    // No group, a zero diameter and an empty volume type: none.
    assert_eq!(nozzle(3), (None, None));
    // Group 2 matches a nozzle whose diameter is unreadable (0 in BambuStudio, so none) and
    // whose unknown volume type reads as Standard.
    assert_eq!(nozzle(4), (None, Some("Standard")));
}

#[test]
fn test_nozzle_elements_may_precede_the_filaments() {
    let plate = parse_slice_info(NOZZLE_XML, 2).expect("plate 2");
    assert_eq!(plate.filaments[0].nozzle_diameter, Some(0.4));
    assert_eq!(
        plate.filaments[0].nozzle_volume_type.as_deref(),
        Some("Standard")
    );
}

#[test]
fn test_group_id_splits_on_spaces_and_a_malformed_nozzle_is_skipped() {
    // `parse_int_list` (`bbs_3mf.cpp`) splits on spaces as well as commas, and an unreadable
    // `<nozzle>` costs only that nozzle, not the plate.
    let xml = r##"<config><plate><metadata key="index" value="1"/>
      <nozzle id=0 nozzle_diameter=0.2/>
      <nozzle id="0" nozzle_diameter="0.6" volume_type="Standard"/>
      <nozzle id="1" nozzle_diameter="0.4" volume_type="Standard"/>
      <filament id="1" type="PLA" color="#FFFFFF" group_id="0 1"/>
    </plate></config>"##;
    let plate = parse_slice_info(xml, 1).expect("plate 1");
    assert_eq!(plate.filaments[0].nozzle_diameter, Some(0.4));
    assert_eq!(
        plate.filaments[0].nozzle_volume_type.as_deref(),
        Some("Standard")
    );
}

#[test]
fn test_parse_reads_dynamic_nozzle_map_nozzles_and_groups() {
    let xml = r##"<config>
      <plate>
        <metadata key="index" value="1"/>
        <metadata key="enable_filament_dynamic_map" value="TRUE"/>
        <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
        <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="High &amp; Odd"/>
        <nozzle id=2 extruder_id="2"/>
        <filament id="1" type="PLA" color="#FFFFFF" group_id="0,1"/>
        <filament id="2" type="PLA" color="#FFFFFF" group_id="x 1"/>
        <filament id="3" type="PLA" color="#FFFFFF"/>
      </plate>
      <plate>
        <metadata key="index" value="2"/>
        <metadata key="enable_filament_dynamic_map" value="false"/>
      </plate>
      <plate>
        <metadata key="index" value="3"/>
        <metadata key="enable_filament_dynamic_map" value="1"/>
      </plate>
      <plate>
        <metadata key="index" value="4"/>
      </plate>
    </config>"##;
    let plate = parse_slice_info(xml, 1).expect("plate 1");
    assert!(plate.dynamic_nozzle_map);
    // The malformed `<nozzle id=2 .../>` is skipped; the rest keep the file's text and order.
    assert_eq!(plate.nozzles.len(), 2);
    assert_eq!(plate.nozzles[0].group_id, 0);
    assert_eq!(plate.nozzles[0].extruder_id, 1);
    assert_eq!(plate.nozzles[0].diameter, "0.4");
    assert_eq!(plate.nozzles[0].volume_type, "Standard");
    assert_eq!(plate.nozzles[1].group_id, 1);
    assert_eq!(plate.nozzles[1].extruder_id, 2);
    assert_eq!(plate.nozzles[1].diameter, "0.6");
    assert_eq!(plate.nozzles[1].volume_type, "High & Odd");
    assert_eq!(plate.filaments[0].nozzle_groups, Vec::from([0, 1]));
    assert_eq!(plate.filaments[1].nozzle_groups, Vec::from([1]));
    assert!(plate.filaments[2].nozzle_groups.is_empty());

    for (index, wanted) in [(2, false), (3, false), (4, false)] {
        let other = parse_slice_info(xml, index).expect("plate");
        assert_eq!(other.dynamic_nozzle_map, wanted, "plate {index}");
        assert!(other.nozzles.is_empty(), "plate {index}");
    }
}

const SEQUENCE_JSON: &str = r#"{
  "plate_1": {"filament_sequence": [1, 3, 1, 2], "nozzle_sequence": [0, 1]},
  "plate_2": {"sequence": [2, 1]},
  "plate_3": {"filament_sequence": [4], "sequence": [9]},
  "plate_4": {"nozzle_sequence": [0]}
}"#;

#[test]
fn test_parse_filament_sequence_keys_and_missing_plate() {
    assert_eq!(
        parse_filament_sequence(SEQUENCE_JSON, 1).unwrap(),
        Vec::from([1, 3, 1, 2])
    );
    // The older key, used when a plate has no `filament_sequence`.
    assert_eq!(
        parse_filament_sequence(SEQUENCE_JSON, 2).unwrap(),
        Vec::from([2, 1])
    );
    // `filament_sequence` wins when both are there.
    assert_eq!(
        parse_filament_sequence(SEQUENCE_JSON, 3).unwrap(),
        Vec::from([4])
    );
    // A plate with neither key, and a plate the file doesn't list.
    assert!(
        parse_filament_sequence(SEQUENCE_JSON, 4)
            .unwrap()
            .is_empty()
    );
    assert!(
        parse_filament_sequence(SEQUENCE_JSON, 9)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn test_parse_filament_sequence_refuses_bad_json() {
    for bad in [
        "not json",
        "",
        r#"{"plate_1": {"filament_sequence": [1, "x"]}}"#,
        r#"{"plate_1": {"filament_sequence": [-1]}}"#,
    ] {
        let result = parse_filament_sequence(bad, 1);
        assert!(
            matches!(result, Err(Error::InvalidProjectFile(_))),
            "{bad:?}: {result:?}"
        );
    }
}

#[tokio::test]
async fn test_read_filament_sequence_from_the_archive() {
    let file = zip(
        &[
            ("Metadata/slice_info.config", 8, XML.as_bytes()),
            (
                "Metadata/filament_sequence.json",
                8,
                SEQUENCE_JSON.as_bytes(),
            ),
        ],
        b"",
    );
    assert_eq!(
        read_filament_sequence(&file[..], 2).await.expect("read"),
        Vec::from([2, 1])
    );
    assert!(
        read_filament_sequence(&file[..], 9)
            .await
            .expect("read")
            .is_empty()
    );

    // No member: empty, where a missing `slice_info.config` is an error.
    let without = zip(&[("Metadata/slice_info.config", 8, XML.as_bytes())], b"");
    assert!(
        read_filament_sequence(&without[..], 1)
            .await
            .expect("read")
            .is_empty()
    );
    assert!(read_plate_filaments(&without[..], 1).await.is_ok());

    // A member that isn't JSON is an invalid project file.
    let broken = zip(&[("Metadata/filament_sequence.json", 0, b"{")], b"");
    assert!(matches!(
        read_filament_sequence(&broken[..], 1).await,
        Err(Error::InvalidProjectFile(_))
    ));
}

#[tokio::test]
async fn test_read_filament_sequence_member_over_its_own_cap_is_refused() {
    // The cap is per member: 1 MiB for the sequence, where `slice_info.config` has 2 MiB.
    let mut big = zip(
        &[("Metadata/filament_sequence.json", ZIP_METHOD_STORED, b"{}")],
        b"",
    );
    let name = b"Metadata/filament_sequence.json";
    let entry = big[..]
        .windows(46 + name.len())
        .position(|w| w.starts_with(b"PK\x01\x02") && &w[46..] == name)
        .unwrap();
    big[entry + 24..entry + 28]
        .copy_from_slice(&(FILAMENT_SEQUENCE_MAX_BYTES as u32 + 1).to_le_bytes());
    let result = read_filament_sequence(&big[..], 1).await;
    match result {
        Err(Error::InvalidProjectFile(msg)) => assert!(msg.contains("cap"), "{msg}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn test_read_project_asks_only_for_what_it_reads() {
    let file = three_mf(ZIP_METHOD_DEFLATE, b"");
    // Nothing asked: an empty result, even from bytes that are no archive.
    let read = read_project(&[0u8; 4][..], &ProjectReadOptions::default(), &mut [])
        .await
        .expect("empty");
    assert_eq!(read, ProjectRead::default());
    // A part that wasn't asked for is an argument error naming its option.
    let mut buf = vec![0u8; TEST_BUFFER];
    let read = read_project(
        &file[..],
        &ProjectReadOptions::default().sliced_for(),
        &mut buf,
    )
    .await
    .expect("read");
    let result = read.filament_sequence(1);
    assert!(
        matches!(&result, Err(Error::InvalidArgument(m)) if m.contains("filament_sequence")),
        "{result:?}"
    );
}

/// `printer_model` of a P1S, which `slice_info.config`'s `printer_model_id` below is derived from.
const PARITY_PROJECT: &str = r#"{"curr_bed_type": "Cool Plate", "printer_model": "Bambu Lab P1S"}"#;

/// A two-plate, dual-nozzle `slice_info.config` with `filament_maps`, `<nozzle>` groups and the dynamic map.
const PARITY_SLICE_INFO: &str = r##"<config>
  <plate>
    <metadata key="index" value="1"/>
    <metadata key="printer_model_id" value="C12"/>
    <metadata key="filament_maps" value="1 2"/>
    <metadata key="enable_filament_dynamic_map" value="true"/>
    <nozzle id="0" extruder_id="1" nozzle_diameter="0.4" volume_type="Standard"/>
    <nozzle id="1" extruder_id="2" nozzle_diameter="0.6" volume_type="High Flow"/>
    <filament id="1" tray_info_idx="GFA00" type="PLA" color="#FFFFFF" group_id="0"/>
    <filament id="2" tray_info_idx="GFB00" type="PETG" color="#FF0000" group_id="0,1"/>
  </plate>
  <plate>
    <metadata key="index" value="2"/>
    <metadata key="printer_model_id" value="C12"/>
    <metadata key="filament_maps" value="2 2"/>
    <nozzle id="0" extruder_id="2" nozzle_diameter="0.6" volume_type="High Flow"/>
    <filament id="2" tray_info_idx="GFB00" type="PETG" color="#00FF00" group_id="0"/>
  </plate>
</config>
"##;

/// Plate 2 overrides the project's bed type; plate 1 follows it.
const PARITY_MODEL_SETTINGS: &str = "<config>\n  <plate>\n    <metadata key=\"plater_id\" value=\"1\"/>\n  </plate>\n  \
    <plate>\n    <metadata key=\"plater_id\" value=\"2\"/>\n    \
    <metadata key=\"bed_type\" value=\"Textured PEI Plate\"/>\n  </plate>\n</config>\n";

const PARITY_SEQUENCE: &str =
    r#"{"plate_1": {"filament_sequence": [1, 2, 1]}, "plate_2": {"sequence": [2]}}"#;

/// A two-plate file in the slicers' member order, with a real central directory.
fn parity_archive() -> Vec<u8> {
    let png = |seed: u8| {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        bytes.extend((0..5000u32).map(|i| (i as u8).wrapping_mul(seed)));
        bytes
    };
    let (p1, p1s, p2, p2s) = (png(3), png(5), png(7), png(11));
    let gcode = vec![7u8; 6000];
    zip(
        &[
            ("[Content_Types].xml", ZIP_METHOD_DEFLATE, b"<Types/>"),
            ("Metadata/plate_1.png", ZIP_METHOD_STORED, &p1[..]),
            ("Metadata/plate_1_small.png", ZIP_METHOD_STORED, &p1s[..]),
            ("Metadata/plate_2.png", ZIP_METHOD_STORED, &p2[..]),
            ("Metadata/plate_2_small.png", ZIP_METHOD_STORED, &p2s[..]),
            ("Metadata/plate_1.json", ZIP_METHOD_DEFLATE, b"{}"),
            ("Metadata/plate_2.json", ZIP_METHOD_DEFLATE, b"{}"),
            ("3D/3dmodel.model", ZIP_METHOD_DEFLATE, b"<model/>"),
            (
                "Metadata/project_settings.config",
                ZIP_METHOD_DEFLATE,
                PARITY_PROJECT.as_bytes(),
            ),
            (
                "Metadata/plate_1.gcode.md5",
                ZIP_METHOD_STORED,
                b"0123456789abcdef",
            ),
            (
                "Metadata/plate_2.gcode.md5",
                ZIP_METHOD_STORED,
                b"fedcba9876543210",
            ),
            ("Metadata/plate_1.gcode", ZIP_METHOD_DEFLATE, &gcode[..]),
            ("Metadata/plate_2.gcode", ZIP_METHOD_DEFLATE, &gcode[..]),
            (
                "Metadata/model_settings.config",
                ZIP_METHOD_DEFLATE,
                PARITY_MODEL_SETTINGS.as_bytes(),
            ),
            (
                "Metadata/slice_info.config",
                ZIP_METHOD_DEFLATE,
                PARITY_SLICE_INFO.as_bytes(),
            ),
            (
                "Metadata/filament_sequence.json",
                ZIP_METHOD_DEFLATE,
                PARITY_SEQUENCE.as_bytes(),
            ),
        ],
        b"",
    )
}

/// What the FTPS route returns for `bytes`: one `ProjectStream` fed the whole file, as a download does, on a printer with two nozzles.
fn ftps_read(options: &ProjectReadOptions, bytes: &[u8]) -> ProjectRead<'static> {
    let options = ProjectReadOptions {
        multi_nozzle: true,
        ..options.clone()
    };
    let mut stream = ProjectStream::new(&options, VecArena::unbounded());
    stream.feed(bytes).expect("stream");
    let (parts, arena) = stream.finish().expect("finish");
    ProjectRead::from_parts(&options, parts, arena).expect("from_parts")
}

/// Asserts the two reads answer every accessor alike; spans and `front_*` fields legitimately differ.
fn assert_parity(options: &ProjectReadOptions, local: &ProjectRead, ftps: &ProjectRead) {
    if options.gcode_plates {
        assert_eq!(local.gcode_plates, ftps.gcode_plates);
    }
    assert_eq!(local.sliced_for().unwrap(), ftps.sliced_for().unwrap());
    for plate in 1..=3 {
        assert_eq!(local.bed_type(plate), ftps.bed_type(plate), "bed {plate}");
        assert_eq!(
            local.filament_sequence(plate).unwrap(),
            ftps.filament_sequence(plate).unwrap(),
            "sequence {plate}"
        );
        match (local.plate_filaments(plate), ftps.plate_filaments(plate)) {
            (Ok(a), Ok(b)) => assert_eq!(a, b, "filaments {plate}"),
            (Err(a), Err(b)) => assert_eq!(
                core::mem::discriminant(&a),
                core::mem::discriminant(&b),
                "filaments {plate}: {a:?} {b:?}"
            ),
            (a, b) => panic!("filaments {plate}: {a:?} {b:?}"),
        }
    }
    let images = |read: &ProjectRead| {
        let mut all: Vec<_> = read
            .images()
            .map(|(plate, kind, bytes)| (plate, kind.member(plate), bytes.to_vec()))
            .collect();
        all.sort();
        all
    };
    assert_eq!(images(local), images(ftps));
}

#[tokio::test]
async fn test_local_read_matches_the_ftps_stream_on_a_dual_nozzle_file() {
    let bytes = parity_archive();
    let dialog = ProjectReadOptions::print_dialog()
        .filament_sequence()
        .images(PlateSelection::All, ImageKinds::PLATE | ImageKinds::SMALL);
    let named = ProjectReadOptions::default()
        .sliced_for()
        .plate_filaments()
        .bed_types()
        .filament_sequence()
        .images(PlateSelection::Only(vec![2]), ImageKinds::SMALL);
    for (label, options) in [("dialog", dialog), ("named members", named)] {
        let mut buf = vec![0u8; 256 * 1024];
        let local = read_project(&bytes[..], &options, &mut buf)
            .await
            .expect(label);
        let ftps = ftps_read(&options, &bytes);
        assert_parity(&options, &local, &ftps);

        // The same answers from a source that returns a few bytes per read.
        let chunked = Chunked {
            bytes: &bytes,
            chunk: 100,
        };
        let mut buf = vec![0u8; 256 * 1024];
        let short = read_project(chunked, &options, &mut buf)
            .await
            .expect(label);
        assert_parity(&options, &short, &ftps);

        // And what the fixture holds, so equality isn't two empty reads.
        let one = local.plate_filaments(1).unwrap();
        assert_eq!(one.filament_maps.as_deref(), Some(&[1, 2][..]), "{label}");
        assert!(one.dynamic_nozzle_map, "{label}");
        assert_eq!(one.nozzles.len(), 2, "{label}");
        assert_eq!(one.filaments[1].nozzle_groups, Vec::from([0, 1]), "{label}");
        assert_eq!(local.sliced_for().unwrap().as_deref(), Some("C12"));
        assert_eq!(local.bed_type(1), Some(BedType::CoolPlate), "{label}");
        assert_eq!(
            local.bed_type(2),
            Some(BedType::TexturedPeiPlate),
            "{label}"
        );
        assert_eq!(
            local.filament_sequence(1).unwrap(),
            Vec::from([1, 2, 1]),
            "{label}"
        );
        assert_eq!(local.filament_sequence(2).unwrap(), Vec::from([2]));
        assert!(local.filament_sequence(9).unwrap().is_empty());
    }
}

#[tokio::test]
async fn test_read_project_with_progress_reports_the_front_and_stops_on_break() {
    let bytes = parity_archive();
    let options = ProjectReadOptions::default().gcode_plates();
    let mut seen = Vec::new();
    let read = read_project_with_progress(&bytes[..], &options, &mut [], |read| {
        seen.push(read);
        ControlFlow::Continue(())
    })
    .await
    .expect("read");
    assert_eq!(read.gcode_plates, Some(Vec::from([1, 2])));
    assert!(seen.len() >= 2, "{seen:?}");
    assert!(seen.windows(2).all(|w| w[0] < w[1]), "{seen:?}");
    assert!(seen.last().is_some_and(|&n| n <= bytes.len() as u64));

    let mut calls = 0;
    let result = read_project_with_progress(&bytes[..], &options, &mut [], |_| {
        calls += 1;
        if calls == 2 {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    })
    .await;
    assert!(matches!(result, Err(Error::Cancelled)), "{result:?}");
    assert_eq!(calls, 2);

    // A read with no front phase never reports.
    let mut calls = 0;
    read_project_with_progress(
        &bytes[..],
        &ProjectReadOptions::default().sliced_for(),
        &mut vec![0u8; TEST_BUFFER],
        |_| {
            calls += 1;
            ControlFlow::Break(())
        },
    )
    .await
    .expect("read");
    assert_eq!(calls, 0);
}
