#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

use super::*;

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
        matches!(result, Err(Error::ProtocolViolation(_))),
        "{result:?}"
    );
    let result = parse_sliced_for(open);
    assert!(
        matches!(result, Err(Error::ProtocolViolation(_))),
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
            matches!(result, Err(Error::ProtocolViolation(_))),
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
            matches!(result, Err(Error::ProtocolViolation(_))),
            "cut {cut}: {result:?}"
        );
    }
    // Not a ZIP at all.
    let junk = [0x5Au8; 300];
    let result = read_plate_filaments(&junk[..], 1).await;
    assert!(
        matches!(result, Err(Error::ProtocolViolation(_))),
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
        matches!(result, Err(Error::ProtocolViolation(_))),
        "{result:?}"
    );
    let stored = three_mf(ZIP_METHOD_STORED, b"");
    let mut bad = stored.clone();
    let at = bad.windows(5).position(|w| w == b"<?xml").unwrap();
    bad[at + 2] ^= 1;
    let result = read_plate_filaments(&bad[..], 1).await;
    assert!(
        matches!(result, Err(Error::ProtocolViolation(_))),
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
        Err(Error::ProtocolViolation(msg)) => assert!(msg.contains("Zip64"), "{msg}"),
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
        Err(Error::ProtocolViolation(msg)) => assert!(msg.contains("cap"), "{msg}"),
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
        matches!(disagree, Err(Error::ProtocolViolation(_))),
        "{disagree:?}"
    );
    let mixed = parse_sliced_for(&model_xml(&["C12", ""]));
    assert!(
        matches!(mixed, Err(Error::ProtocolViolation(_))),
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
        Err(Error::ProtocolViolation(_))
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
            matches!(result, Err(Error::ProtocolViolation(_))),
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

    // A member that isn't JSON is a protocol violation.
    let broken = zip(&[("Metadata/filament_sequence.json", 0, b"{")], b"");
    assert!(matches!(
        read_filament_sequence(&broken[..], 1).await,
        Err(Error::ProtocolViolation(_))
    ));
}
