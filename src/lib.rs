#![cfg_attr(not(feature = "std"), no_std)]
#![deny(missing_docs)]

//! # bambino
//!
//! Talk to Bambu Lab 3D printers over your local network.
//!
//! `bambino` is an async Rust library that speaks the Bambu Lab LAN protocol —
//! MQTT for commands and telemetry, implicit FTPS and the port-6000 file tunnel for
//! file management, the port-6000 binary camera stream, and SSDP for printer
//! discovery. It compiles to three targets from one codebase:
//!
//! | Target | Runtime | TLS | Feature flags |
//! |--------|---------|-----|---------------|
//! | Host (desktop/server) | tokio | rustls | `default` = `["std", "tokio"]` |
//! | ESP-IDF (ESP32, FreeRTOS) | std threads | ESP-TLS | `esp-idf` |
//! | Bare-metal (embassy) | embassy | mbedtls-rs | `embassy` with `default-features = false` (implies `alloc`) |
//!
//! All network I/O goes through abstract traits in the [`io`] module, so library
//! code never touches `tokio::` or `std::net::` directly.
//!
//! # Quick start
//!
//! ```rust,ignore
//! use bambino::client::{PrinterClient, TelemetryEvent};
//! use bambino::identity::PrinterIdentity;
//! use bambino::io::TlsVersions;
//! use bambino::io::tokio::{TokioRawStreamFactory, TokioTlsConnector, TokioTimer};
//!
//! async fn example() -> Result<(), bambino::Error> {
//!     // Printer certs chain to BBL's private CA, absent from OS trust stores;
//!     // skip verification unless you can supply that CA
//!     let tls = TokioTlsConnector::unverified(TlsVersions::Default);
//!
//!     // Create a lazy client — MQTT connects automatically on first use
//!     let mut printer = PrinterClient::new(
//!         tls, TokioRawStreamFactory,
//!         PrinterIdentity::new("192.168.1.100", "SERIAL123456", "12345678"),
//!     )
//!     .with_timer(TokioTimer::new());
//!
//!     // First method call triggers the MQTT connection
//!     printer.request_pushall().await?;
//!
//!     loop {
//!         match printer.poll_telemetry().await? {
//!             TelemetryEvent::Report(report, _raw) => {
//!                 if let Some(bed) = report.bed_temperatures() {
//!                     println!("Bed: {}°C / {}°C target", bed.actual, bed.target);
//!                 }
//!             }
//!             // Every command's outcome: accepted, refused, no verdict, timed out, or lost
//!             TelemetryEvent::Command(resolution, _raw) => {
//!                 println!("{}: {:?}", resolution.handle.command(), resolution.outcome);
//!             }
//!             // Whether the printer accepts commands; read-only with Developer Mode off
//!             TelemetryEvent::ControlAccess(access) => println!("{access}"),
//!             TelemetryEvent::Unknown(_) => {}
//!         }
//!     }
//! }
//! ```
//!
//! # Feature flags
//!
//! | Flag | What it enables |
//! |------|-----------------|
//! | `std` | Standard library, `serde`/`serde_json` std features |
//! | `tokio` | Tokio runtime, rustls TLS (implies `std`) |
//! | `cli` | The `bambino-cli` binary (implies `tokio`) |
//! | `esp-idf` | ESP-IDF (`esp-idf-svc`) on ESP32 FreeRTOS targets (implies `std`) |
//! | `embassy` | Embassy async runtime, mbedtls-rs TLS, embassy-net (implies `alloc`; pair with `default-features = false` / `--no-default-features` for a no_std build, since features only add) |
//! | `alloc` | Heap allocation for `no_std` environments (String, Vec, format!) |
//!
//! # Module guide
//!
//! - [`identity`] — [`identity::PrinterIdentity`], the IP + serial + access code bundle every
//!   connection is built from.
//! - [`client`] — The main entry point. [`client::PrinterClient`] coordinates MQTT, FTPS,
//!   the file tunnel and the binary camera in one interface, with methods for thermal
//!   control, motion, print jobs, files, etc. It routes each file call to FTPS or the
//!   tunnel by printer and storage, and applies the model's quirks itself.
//! - [`mqtt`] — Low-level MQTT v3.1.1 client and command serialization.
//! - [`ftps`] — Low-level implicit FTPS client for SD card file operations.
//! - [`file_tunnel`] — Low-level port-6000 file service on newer printers: internal storage and
//!   the running job's files.
//! - [`upload`] — [`upload::UploadSource`], the byte source an upload reads its file from a chunk
//!   at a time, so a large `.3mf` can stream from an SD card instead of sitting in RAM.
//! - [`discovery`] — SSDP-based printer discovery on the local network.
//! - [`types`] — Telemetry schemas, version info, and shared data types.
//! - [`models`] — Printer model identification from serial numbers.
//! - [`quirks`] — Per-model behavioral differences (fan mapping, door sensors, temp limits, etc.).
//! - [`io`] — Transport abstraction traits ([`io::AsyncIo`], [`io::TlsConnector`], etc.).
//! - [`ams`] — AMS filament system helpers (slot mapping, presence detection).
//! - [`camera`] — Camera streaming protocols (binary JPEG on port 6000, RTSPS on port 322).
//! - [`diagnostics`] — HMS alert decoding and K-profile (Linear Advance) management.
//! - [`error`] — The unified [`Error`] type.
//!
//! `mqtt`, `ftps` and `file_tunnel` are building blocks below `PrinterClient`: calling them
//! directly skips its storage routing and model checks (safety limits, the sliced-for-model
//! check).

// Not gated on `not(feature = "std")`: `alloc::` paths need this declaration in edition 2018+
// whether or not `std` is present, and `io/embassy.rs` names `alloc::ffi::CString` directly.
// Keeping the `std` exclusion made the otherwise-valid `embassy` + `std` combination fail to
// compile, which is exactly the combination that lets embassy-only code be tested on the host.
#[cfg(feature = "alloc")]
extern crate alloc;

pub mod error;
pub mod identity;
pub mod io;
pub mod models;

pub mod ams;
pub mod camera;
pub mod client;
pub mod diagnostics;
pub mod discovery;
pub mod file_tunnel;
pub mod ftps;
pub mod mqtt;
pub mod quirks;
pub mod types;
pub mod upload;

// Platform-agnostic test doubles (`MockTimer`, `MockIo`) shared by every `#[cfg(test)]` module.
// Deliberately not gated on any platform feature: a test double that pulled in `crate::io::tokio`
// would make the whole unit-test surface fail to compile under `alloc`/`embassy`, which is what
// kept no_std code untestable (#291).
#[cfg(test)]
mod test_support;

#[doc(inline)]
pub use error::Error;
#[doc(inline)]
pub use identity::PrinterIdentity;
#[doc(inline)]
pub use models::{PrinterModel, resolve_model, supported_models};
