//! # FTPS File Transfer Client
//!
//! Implicit FTPS client for reading and writing files on the printer's SD card.
//!
//! [`FtpsClient`] is the TLS control session; [`Ftps`] pairs it with the connector, data-channel
//! factory and timer and runs the operations: passive-mode data connections and FTP command
//! sequencing. It supports listing directories, uploading/downloading
//! files, checking free space, and basic file management (rename, delete, mkdir).
//! The [`parser`] submodule handles UNIX-style directory listing output.

pub mod client;
pub mod parser;
pub mod project;
pub(crate) mod protocol;

/// Implicit-TLS FTPS port every Bambu printer serves its storage on.
pub const FTPS_PORT: u16 = 990;

pub use client::{Ftps, FtpsClient, TlsVersionCheck};

/// Largest file `Ftps` uploads or downloads, in bytes (512 MiB).
pub const MAX_TRANSFER_BYTES: usize = protocol::FTPS_MAX_TRANSFER_BYTES;
pub use parser::{
    CurrentDateTime, FtpFile, FtpTimestamp, parse_mdtm_timestamp, parse_unix_listing,
};
