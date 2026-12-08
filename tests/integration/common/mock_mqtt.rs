//! # Mock MQTT Broker & Shared Test Helpers
//!
//! Provides a deterministic, state-machine driven MQTT v3.1.1 broker designed to test
//! the `MqttClient` over in-memory `tokio::io::duplex` streams.
//!
//! **Behavioral Design:**
//! 1. Awaits and acknowledges the standard `CONNECT` and `SUBSCRIBE` handshakes.
//! 2. Enters a `tokio::select!` multiplexing loop to simultaneously handle incoming
//!    client commands (echoing `PUBACK` confirmations) and outgoing telemetry injections.
//! 3. Telemetry injection is controlled by the test suite via a `mpsc::Receiver`. When
//!    the test suite pushes a JSON payload into the channel, the mock broker wraps it
//!    in a QoS 1 `PUBLISH` frame and transmits it to the client.

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, DuplexStream};
use tokio::sync::{mpsc, oneshot};

// MQTT v3.1.1 packet type codes (upper 4 bits of fixed header byte)
pub const PACKET_TYPE_CONNECT: u8 = 1;
pub const PACKET_TYPE_PUBLISH: u8 = 3;
pub const PACKET_TYPE_PUBACK: u8 = 4;
pub const PACKET_TYPE_SUBSCRIBE: u8 = 8;
pub const PACKET_TYPE_PINGREQ: u8 = 12;
pub const PACKET_TYPE_DISCONNECT: u8 = 14;

// MQTT fixed header bytes for outgoing/expected packet types
pub const HEADER_CONNECT: u8 = 0x10;
pub const HEADER_CONNACK: u8 = 0x20;
pub const HEADER_PUBLISH_QOS1: u8 = 0x32;
pub const HEADER_PUBACK: u8 = 0x40;
pub const HEADER_SUBSCRIBE: u8 = 0x82;
pub const HEADER_SUBACK: u8 = 0x90;
pub const HEADER_PINGRESP: u8 = 0xD0;

/// Encodes an integer into the standard MQTT variable-length remaining length format.
fn encode_remaining_length(mut len: usize) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let mut byte = (len % 128) as u8;
        len /= 128;
        if len > 0 {
            byte |= 128;
        }
        bytes.push(byte);
        if len == 0 {
            break;
        }
    }
    bytes
}

/// Bits 1-2 of a PUBLISH fixed header: the QoS level (mirrors the client codec's mask).
const PUBLISH_QOS_MASK: u8 = 0b0000_0110;

/// Builds a QoS 1 PUBLISH frame — the one encoder both [`send_publish_payload`] and the broker use.
pub fn build_publish(topic: &str, packet_id: u16, payload: &[u8]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + topic.len() + payload.len());
    body.extend_from_slice(&(topic.len() as u16).to_be_bytes());
    body.extend_from_slice(topic.as_bytes());
    body.extend_from_slice(&packet_id.to_be_bytes());
    body.extend_from_slice(payload);
    let mut packet = vec![HEADER_PUBLISH_QOS1];
    packet.extend_from_slice(&encode_remaining_length(body.len()));
    packet.extend(body);
    packet
}

/// Splits a PUBLISH body (after the fixed header) into topic, packet id (QoS 1+) and payload.
pub fn parse_publish(header: u8, body: &[u8]) -> (&str, Option<u16>, &[u8]) {
    let topic_len = u16::from_be_bytes([body[0], body[1]]) as usize;
    let topic = std::str::from_utf8(&body[2..2 + topic_len]).expect("UTF-8 topic");
    let mut rest = &body[2 + topic_len..];
    let packet_id = if (header & PUBLISH_QOS_MASK) >> 1 >= 1 {
        let id = u16::from_be_bytes([rest[0], rest[1]]);
        rest = &rest[2..];
        Some(id)
    } else {
        None
    };
    (topic, packet_id, rest)
}

/// The topic a printer reports on.
fn report_topic(serial: &str) -> String {
    bambino::mqtt::report_topic(serial)
}

tokio::task_local! {
    /// The serial the broker task serves, set by `spawn_broker` and read by the handshake and
    /// `read_publish_payload` to check the topics and credentials the client used.
    static BROKER_SERIAL: String;
}

/// Runs `broker` with `serial` as the serial it checks the client's topics against.
pub async fn serving_serial<Fut: std::future::Future>(serial: String, broker: Fut) -> Fut::Output {
    BROKER_SERIAL.scope(serial, broker).await
}

/// The serial this broker task serves; panics outside a task started by `spawn_broker`.
fn broker_serial() -> String {
    BROKER_SERIAL
        .try_with(String::clone)
        .expect("MQTT mock used outside a task spawned by spawn_broker / with_broker")
}

/// Reads a length-prefixed (u16 big-endian) UTF-8 string from `buf`, returning it and the rest.
fn take_mqtt_string(buf: &[u8]) -> (&str, &[u8]) {
    let len = u16::from_be_bytes([buf[0], buf[1]]) as usize;
    let s = std::str::from_utf8(&buf[2..2 + len]).expect("UTF-8 MQTT string");
    (s, &buf[2 + len..])
}

/// MQTT CONNECT flag bits for username and password presence.
const CONNECT_FLAG_USERNAME: u8 = 0x80;
const CONNECT_FLAG_PASSWORD: u8 = 0x40;

/// Asserts the CONNECT packet carries the `bblp` username and the mock's `ACCESS_CODE`.
fn assert_connect_credentials(body: &[u8]) {
    let (protocol, rest) = take_mqtt_string(body);
    assert_eq!(protocol, "MQTT", "CONNECT protocol name");
    // Protocol level (1), connect flags (1), keep-alive (2).
    let flags = rest[1];
    let rest = &rest[4..];
    let (_client_id, rest) = take_mqtt_string(rest);
    assert_eq!(
        flags & (CONNECT_FLAG_USERNAME | CONNECT_FLAG_PASSWORD),
        CONNECT_FLAG_USERNAME | CONNECT_FLAG_PASSWORD,
        "CONNECT must carry a username and password"
    );
    let (user, rest) = take_mqtt_string(rest);
    let (password, _) = take_mqtt_string(rest);
    assert_eq!(user, "bblp", "CONNECT username");
    assert_eq!(
        password,
        crate::common::client::ACCESS_CODE,
        "CONNECT password"
    );
}

/// Reads a single, complete MQTT frame from an asynchronous stream.
///
/// **Not cancellation-safe**: internally awaits across several sequential reads
/// (header, variable-length remaining-length bytes, payload). If this future is dropped
/// mid-flight — e.g. as a losing branch of `tokio::select!` — bytes already consumed from
/// `stream` are gone for good, desyncing any subsequent read from that same stream. A caller
/// racing this in `select!` must keep the same in-flight call alive across loop iterations
/// (e.g. via `tokio::pin!` + `.set()`, as `run_mock_mqtt_broker` does) rather than
/// reconstructing the future on every iteration.
///
/// **This mock cannot verify write/read framing changes** (see
/// `.claude/rules/wire-framing-hardware-verification.md`). It consumes the stream with
/// `read_exact` regardless of how many `write_all` calls produced the bytes, so it cannot tell
/// `write_frame` from `write_frame_with_timer`'s raced write, and cannot detect a partial frame
/// a timed-out write left on the wire. `tests/integration/mqtt_test.rs` covers only the happy path:
/// `write_poisoned`, `MQTT_WRITE_TIMEOUT_SECS`, `MQTT_READ_TIMEOUT_SECS`, and frame resumption
/// live in in-crate unit tests over `tokio::io::duplex`. A green `tests/integration/mqtt_test.rs` is
/// therefore not evidence for that class of change — it needs hardware.
pub async fn read_packet<R: AsyncRead + Unpin>(
    stream: &mut R,
) -> Result<(u8, Vec<u8>), std::io::Error> {
    let mut header = [0u8; 1];
    stream.read_exact(&mut header).await?;

    let mut rem_len: usize = 0;
    let mut multiplier: usize = 1;
    loop {
        let mut byte = [0u8; 1];
        stream.read_exact(&mut byte).await?;
        let b = byte[0];
        rem_len += ((b & 127) as usize) * multiplier;
        if (b & 128) == 0 {
            break;
        }
        multiplier *= 128;
    }

    let mut payload = vec![0u8; rem_len];
    if rem_len > 0 {
        stream.read_exact(&mut payload).await?;
    }

    Ok((header[0], payload))
}

/// Simulates the standard MQTTS CONNECT + SUBSCRIBE handshake sequence.
///
/// Reads and validates the CONNECT packet, replies with CONNACK (accepted),
/// then reads and validates the SUBSCRIBE packet, replies with SUBACK (QoS 1 granted).
pub async fn handle_mqtt_handshake(stream: &mut DuplexStream) {
    handshake_for(stream, &broker_serial()).await;
}

/// [`handle_mqtt_handshake`] for an explicit `serial`: also checks the CONNECT credentials and
/// that the SUBSCRIBE is for `serial`'s report topic.
async fn handshake_for(stream: &mut DuplexStream, serial: &str) {
    // 1. Validate CONNECT packet
    let (header, connect) = read_packet(stream)
        .await
        .expect("Failed to read CONNECT packet");
    assert_eq!(
        header, HEADER_CONNECT,
        "Expected CONNECT header (0x{:02X})",
        HEADER_CONNECT
    );
    assert_connect_credentials(&connect);

    // Reply with CONNACK (accepted)
    stream
        .write_all(&[HEADER_CONNACK, 0x02, 0x00, 0x00])
        .await
        .expect("Failed to write CONNACK response");
    stream.flush().await.expect("Failed to flush CONNACK");

    // 2. Validate SUBSCRIBE packet
    let (header, payload) = read_packet(stream)
        .await
        .expect("Failed to read SUBSCRIBE packet");
    assert_eq!(
        header, HEADER_SUBSCRIBE,
        "Expected SUBSCRIBE header (0x{:02X})",
        HEADER_SUBSCRIBE
    );
    // Packet id (2), then the topic filter and requested QoS.
    let (filter, _) = take_mqtt_string(&payload[2..]);
    assert_eq!(filter, report_topic(serial), "SUBSCRIBE topic filter");

    // Reply with SUBACK, echoing the packet ID and granting QoS 1
    stream
        .write_all(&[HEADER_SUBACK, 0x03, payload[0], payload[1], 0x01])
        .await
        .expect("Failed to write SUBACK response");
    stream.flush().await.expect("Failed to flush SUBACK");
}

/// Intercepts and parses the JSON body of the next MQTT PUBLISH packet sent by the client.
/// Silently skips any PUBACK frames that arrive before the PUBLISH (these are the client's
/// acknowledgements for server-sent PUBLISH frames).
pub async fn read_publish_payload(stream: &mut DuplexStream) -> serde_json::Value {
    loop {
        let (header, packet) = read_packet(stream).await.expect("Failed to read packet");
        let packet_type = header >> 4;
        if packet_type == PACKET_TYPE_PUBACK {
            continue;
        }
        assert_eq!(
            header, HEADER_PUBLISH_QOS1,
            "Expected PUBLISH QoS 1 header (0x{:02X}), got 0x{:02X}",
            HEADER_PUBLISH_QOS1, header
        );

        let (topic, _, payload) = parse_publish(header, &packet);
        assert_eq!(
            topic,
            bambino::mqtt::request_topic(&broker_serial()),
            "PUBLISH topic"
        );
        return serde_json::from_slice(payload).expect("Failed to parse PUBLISH JSON payload");
    }
}

/// Reads the client's next PUBLISH, asserts it is a `gcode_line` command, and returns its `param`.
pub async fn read_gcode_param(stream: &mut DuplexStream) -> String {
    let json = read_publish_payload(stream).await;
    assert_eq!(
        json["print"]["command"], "gcode_line",
        "expected a gcode_line command, got {json}"
    );
    json["print"]["param"]
        .as_str()
        .unwrap_or_else(|| panic!("gcode_line without a string param: {json}"))
        .to_string()
}

/// Publishes server-side reports on one serial's report topic, numbering packet ids and consuming each PUBACK.
///
/// The only way a test publishes a report: pairing each PUBLISH with its PUBACK here keeps the
/// stream in sync. A PUBACK left unread desyncs the next [`read_publish_payload`] far from the
/// cause, so the raw [`send_publish_payload`]/[`read_puback`] pair is private to this module.
pub struct ReportPublisher {
    topic: String,
    next_packet_id: u16,
}

impl ReportPublisher {
    /// A publisher on `serial`'s report topic.
    pub fn new(serial: &str) -> Self {
        Self {
            topic: report_topic(serial),
            next_packet_id: 5000,
        }
    }

    /// Publishes `payload` and reads the client's PUBACK for it.
    pub async fn publish(&mut self, stream: &mut DuplexStream, payload: &[u8]) {
        let id = self.next_packet_id;
        self.next_packet_id = self.next_packet_id.wrapping_add(1);
        send_publish_payload(stream, &self.topic, id, payload).await;
        read_puback(stream).await;
    }
}

/// Reads and discards the client's PUBACK for a server-sent PUBLISH.
async fn read_puback(stream: &mut DuplexStream) {
    let (header, _) = read_packet(stream).await.expect("Failed to read PUBACK");
    assert_eq!(
        header >> 4,
        PACKET_TYPE_PUBACK,
        "Expected PUBACK packet type"
    );
}

/// Sends a QoS 1 PUBLISH frame containing `payload` on the given `topic` from the server side.
async fn send_publish_payload(
    stream: &mut DuplexStream,
    topic: &str,
    packet_id: u16,
    payload: &[u8],
) {
    let packet = build_publish(topic, packet_id, payload);
    stream
        .write_all(&packet)
        .await
        .expect("Failed to write PUBLISH");
    stream.flush().await.expect("Failed to flush PUBLISH");
}

/// Executes the mock MQTT v3.1.1 broker task on the provided bidirectional stream.
///
/// * `stream`: The broker-side end of the duplex TCP control stream.
/// * `serial`: The mocked printer serial number (used for telemetry topic formatting).
/// * `inject_rx`: Channel receiver used by the test suite to push mock telemetry payloads.
/// * `ack_tx`: A oneshot channel used to signal the test suite the exact moment a `PUBACK`
///   is flushed to the client socket, preventing race conditions.
///
/// `read_packet` isn't cancellation-safe (see its doc comment), so it must never be
/// raced directly inside the `select!` loop below — a losing race on a fresh call every
/// iteration would silently discard header/length bytes already read off the wire, desyncing
/// every later packet parse. Instead, a dedicated task owns the read half exclusively and
/// forwards each complete packet through an `mpsc` channel; both `packet_rx.recv()` and
/// `inject_rx.recv()` in the `select!` below are inherently cancellation-safe, so racing them
/// against each other is always safe regardless of which one resolves first.
pub async fn run_mock_mqtt_broker(
    mut stream: DuplexStream,
    serial: String,
    mut inject_rx: mpsc::Receiver<Vec<u8>>,
    ack_tx: oneshot::Sender<()>,
) {
    handshake_for(&mut stream, &serial).await;

    let (mut read_half, mut write_half) = tokio::io::split(stream);

    let (packet_tx, mut packet_rx) = mpsc::channel::<std::io::Result<(u8, Vec<u8>)>>(1);
    tokio::spawn(async move {
        loop {
            let result = read_packet(&mut read_half).await;
            let is_err = result.is_err();
            if packet_tx.send(result).await.is_err() || is_err {
                break;
            }
        }
    });

    // Enter Multiplexing Event Loop
    let mut server_packet_id: u16 = 1000;
    let topic = report_topic(&serial);
    let mut ack_sender = Some(ack_tx);

    loop {
        tokio::select! {
            // A: Listen for incoming client packets, forwarded by the reader task above
            result = packet_rx.recv() => {
                let Some(result) = result else {
                    // Reader task ended (its own read errored and it exited) — nothing more
                    // will ever arrive on this channel.
                    break;
                };
                match result {
                    Ok((header, payload)) => {
                        let packet_type = header >> 4;
                        match packet_type {
                            PACKET_TYPE_PUBLISH => {
                                if let (published_topic, Some(id), _) =
                                    parse_publish(header, &payload)
                                {
                                    assert_eq!(
                                        published_topic,
                                        bambino::mqtt::request_topic(&serial),
                                        "PUBLISH topic"
                                    );
                                    let [id_msb, id_lsb] = id.to_be_bytes();
                                    write_half
                                        .write_all(&[HEADER_PUBACK, 0x02, id_msb, id_lsb])
                                        .await
                                        .expect("Failed to write PUBACK");
                                    write_half.flush().await.expect("Failed to flush PUBACK");

                                    if let Some(tx) = ack_sender.take() {
                                        let _ = tx.send(());
                                    }
                                }
                            }
                            PACKET_TYPE_PINGREQ => {
                                write_half
                                    .write_all(&[HEADER_PINGRESP, 0x00])
                                    .await
                                    .expect("Failed to write PINGRESP");
                                write_half.flush().await.expect("Failed to flush PINGRESP");
                            }
                            PACKET_TYPE_DISCONNECT => {
                                break;
                            }
                            PACKET_TYPE_PUBACK => {
                                // Client acknowledged our telemetry — safely ignore in mock
                            }
                            _ => panic!("Unexpected MQTT packet type received: {}", packet_type),
                        }
                    }
                    Err(_) => break,
                }
            }

            // B: Listen for test-suite payload injections
            Some(injection_payload) = inject_rx.recv() => {
                let packet = build_publish(&topic, server_packet_id, &injection_payload);
                server_packet_id = server_packet_id.wrapping_add(1);

                write_half.write_all(&packet).await.expect("Failed to write injected PUBLISH");
                write_half.flush().await.expect("Failed to flush injected PUBLISH");
            }
        }
    }
}
