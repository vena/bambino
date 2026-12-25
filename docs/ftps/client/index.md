*[bambino](../../index.md) / [ftps](../index.md) / [client](index.md)*

---

# Module `client`

# Implicit FTPS Client Implementation

Implements a secure, platform-agnostic, asynchronous FTPS client designed to execute
over our abstract `AsyncIo` boundaries. This client coordinates implicitly encrypted control channels
on Port 990, Passive port negotiation, TLS session wrapping (with A1-series plaintext bypass),
whitespace-insensitive UNIX listings parsing, and robust chunked uploads [REF-FTPS-CONN] [REF-FTPS-OPS].

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`Ftps`](#ftps) | struct | The FTPS operations: a [`FtpsClient`](#ftpsclient) session paired with the connector, data-channel factory and timer it runs against. |
| [`FtpsClient`](#ftpsclient) | struct | One implicit-FTPS control session: the TLS control stream plus the state that ends with it. |
| [`TlsVersionCheck`](#tlsversioncheck) | enum | Whether [`FtpsClient`](#ftpsclient) checks the negotiated TLS version on models that need TLS 1.2 for FTPS. |

## Types

### `Ftps<'a, RawIO, Tls, Factory, T>`

```rust
struct Ftps<'a, RawIO, Tls, Factory, T>
where
    RawIO: AsyncIo,
    Tls: TlsConnector<RawIO> {
    // [REDACTED: Private Fields]
}
```

The FTPS operations: a [`FtpsClient`](#ftpsclient) session paired with the connector, data-channel factory and timer it runs against.

Borrowed from a `PrinterClient` by [`PrinterClient::ftps`](../../client/index.md#printerclient)
for the length of one use, or built with [`new`](#ftps) by a consumer that drives a
[`FtpsClient`](#ftpsclient) itself. The connector opens each data channel's TLS session and closes it,
the factory dials the passive port, and the timer bounds every dial, handshake, read and
write against a per-call wall-clock deadline (see `FTPS_READ_TIMEOUT_SECS`,
`FTPS_DATA_CONNECT_TIMEOUT_SECS` and `FTPS_TRANSFER_CONFIRM_TIMEOUT_SECS` in `protocol.rs`).
Under `DummyTimer` nothing is bounded (this crate's `DummyTimer` convention). The session's
poisoning rules are on [`FtpsClient`](#ftpsclient).

**Dropping an operation's future ends the session**, unless it was dropped between commands
(`PASV` answered, data channel still being dialed): the printer still owes a reply, so the
session is left poisoned and `PrinterClient::ftps()` reconnects. The printer may carry out the
command anyway, and an upload dropped after `STOR` can leave a partial file at its path.

#### Implementations

- <span id="ftps-new"></span>`fn new(session: &'a mut FtpsClient<<Tls as >::Stream>, tls: &'a Tls, factory: &'a Factory, timer: &'a T) -> Self` — [`FtpsClient`](#ftpsclient), [`TlsConnector`](../../io/index.md#tlsconnector)

  Pairs `session` with the connector, data-channel factory and timer to run its operations against.

  `tls` must be the connector `session` was connected through.

- <span id="ftps-is-poisoned"></span>`fn is_poisoned(&self) -> bool`

  Returns true once a control-channel desync is possible; see [`FtpsClient::is_poisoned`](#ftpsclient).

- <span id="ftps-list-directory"></span>`async fn list_directory(&mut self, remote_path: &str, now: impl Into<CurrentDateTime>) -> Result<Vec<FtpFile>, Error>` — [`CurrentDateTime`](../parser/index.md#currentdatetime), [`FtpFile`](../parser/index.md#ftpfile), [`Error`](../../error/index.md#error)

  Queries the storage server for raw directory listings and parses their structures.

  `now` must carry the **printer's** wall-clock time, not the host's. A `LIST` line omits
  the year for recently-modified files, and the printer's clock is the reference vsFTPd used
  when deciding to omit it. Bambu printers in LAN mode routinely never sync time, so the two
  clocks can be years apart; see [`CurrentDateTime`](../parser/index.md#currentdatetime) for how to recover the printer's and what
  passing host time instead costs. Entries whose year came from `now` are flagged with
  [`FtpFile::year_is_inferred`](../parser/index.md#ftpfile). To have the reference handled for you, list through
  [`PrinterClient::list_folder`](../../client/index.md#printerclient), which can read the
  printer's clock itself
  ([`with_printer_clock_probe`](../../client/index.md#printerclient)).

  Returns at most [`FTP_MAX_LISTING_ENTRIES`](../parser/index.md#ftp-max-listing-entries) entries. To reuse a vector's capacity across
  listings, use [`list_directory_into`](#ftps); to place a listing's
  memory yourself, use [`list_directory_each`](#ftps).

- <span id="ftps-list-directory-into"></span>`async fn list_directory_into(&mut self, remote_path: &str, now: impl Into<CurrentDateTime>, files: &mut Vec<FtpFile>) -> Result<(), Error>` — [`CurrentDateTime`](../parser/index.md#currentdatetime), [`FtpFile`](../parser/index.md#ftpfile), [`Error`](../../error/index.md#error)

  Lists a directory like [`list_directory`](#ftps), into `files`, which is cleared first.

  Keeps `files`' capacity, so polling a directory with one vector stops reallocating once it
  has grown to the listing's size. That saves allocations, not placement: the vector and each
  entry's `name` still come from the global allocator. Use
  [`list_directory_each`](#ftps) to decide where entries live.

  # Errors

  As for `list_directory`. On error `files` is left empty, never holding part of a listing.

- <span id="ftps-list-directory-each"></span>`async fn list_directory_each(&mut self, remote_path: &str, now: impl Into<CurrentDateTime>, on_entry: impl FnMut(FtpFile)) -> Result<(), Error>` — [`CurrentDateTime`](../parser/index.md#currentdatetime), [`FtpFile`](../parser/index.md#ftpfile), [`Error`](../../error/index.md#error)

  Lists a directory like [`list_directory`](#ftps), handing each entry to `on_entry` as its line arrives.

  Nothing is collected, so the caller decides where entries live; bambino keeps one line
  buffer of at most 4 KiB. `now` is as for `list_directory`. The same per-line leniency
  applies: a malformed or non-UTF-8 line skips that entry only, and so does a line over the
  buffer, which no real entry reaches (a name is at most 255 bytes on ext4, 765 on FAT).
  No entry cap applies; every parsed entry is delivered.

  # Errors

  As for `list_directory`. **Entries delivered before an error are not a complete
  listing; discard them.** In particular a `426` final reply whose payload is empty or
  doesn't end on a line terminator is [`Error::ProtocolViolation`](../../error/index.md#error), after the complete
  lines before the cut were already delivered.

- <span id="ftps-get-file-size"></span>`async fn get_file_size(&mut self, remote_path: &str) -> Result<u64, Error>` — [`Error`](../../error/index.md#error)

  Queries the exact size of a file stored on the printer's MicroSD card.

- <span id="ftps-modification-time"></span>`async fn modification_time(&mut self, remote_path: &str) -> Result<Option<FtpTimestamp>, Error>` — [`FtpTimestamp`](../parser/index.md#ftptimestamp), [`Error`](../../error/index.md#error)

  Queries a file's absolute modification time via `MDTM`, to one-second resolution.

  This is the only path to a file timestamp that doesn't go through a reference clock: the
  `213 YYYYMMDDHHMMSS` reply carries an explicit four-digit year, where a `LIST` line omits
  the year entirely for recently-modified files (see [`CurrentDateTime`](../parser/index.md#currentdatetime)). It's still the
  printer's own notion of when the file was written; an unsynced printer answers
  confidently and wrongly rather than ambiguously.

  Confirmed working on a P1S (`reference/02_ftps.md` §2.2); unverified on other models, which
  is why the return is an `Option`. These firmware builds are trimmed (the same P1S answers
  `502` to `STAT` even though stock vsFTPd implements it), so `Ok(None)` is returned on
  `500`/`502` and callers should treat it as "fall back to the `LIST` heuristic", not as an
  error. A missing file still surfaces as `Err`, not `None`: unsupported and absent are
  different answers.

  This is a per-file query, not a listing strategy: it costs a round trip each, and a
  well-used printer's card holds thousands of files. Resolving a directory this way is not
  worth offering: use `list_directory` against a [`CurrentDateTime`](../parser/index.md#currentdatetime) reference for that, and
  reach for `MDTM` when one file's timestamp needs to be exact.

- <span id="ftps-delete-file"></span>`async fn delete_file(&mut self, remote_path: &str) -> Result<(), Error>` — [`Error`](../../error/index.md#error)

  Removes a targeted file from non-volatile storage.

  Idempotent: deleting a file that is already gone returns `Ok`; a target the printer refused
  to remove is [`Error::FtpReply`](../../error/index.md#error). The printer answers both with a bare `550`, so on a `550`
  this lists the parent directory and succeeds only if the target is no longer there
  (GitHub issue #392).

- <span id="ftps-upload-from"></span>`async fn upload_from(&mut self, remote_path: &str, source: impl UploadSource) -> Result<(), Error>` — [`UploadSource`](../../upload/index.md#uploadsource), [`Error`](../../error/index.md#error)

  Uploads a source's bytes to MicroSD card storage, reading it a chunk at a time.

  **Flush and Close Race Mitigation:**
  1. Send a TLS `close_notify` on the passive data channel once the payload is written,
     bounded by `FTPS_WRITE_TIMEOUT_SECS`. The close does not wait for the printer's own
     `close_notify` (vsFTPd doesn't send one), and a failure or timeout is logged and ignored
     rather than failing the transfer. Plaintext data channels are simply dropped.
  2. Wait up to 300 seconds for the `226` transfer confirmation to print. Issuing downstream
     print commands prior to this confirmation halts the printer due to microSD write latency exceptions [REF-FTPS-FLUSH].
  3. Unconditionally verify the uploaded size via the `SIZE` command on both a `226` and a
     transient `426` reply — this guards against silent SD card write truncation on every
     model, not only the P2S/X2D TLS 1.3 close race [REF-FTPS-CONN]. A size mismatch is
     [`Error::DiskWriteFailure`](../../error/index.md#error); a final reply other than `226`/`426` is [`Error::FtpReply`](../../error/index.md#error);
     both arrive wrapped in [`Error::UploadIncomplete`](../../error/index.md#error) (below).

  A source larger than [`MAX_TRANSFER_BYTES`](../index.md#max-transfer-bytes) is refused
  with [`Error::InvalidArgument`](../../error/index.md#error) before anything is sent: `download_file` would refuse to
  read it back.

  **A source error ends this session.** One that fails, returns no bytes before its
  [`len`](../../upload/index.md#uploadsource), or returns more than asked for fails the upload mid-transfer,
  with the data channel half written and the final reply still owed. The client is poisoned,
  and `PrinterClient::ftps()` reconnects.

  **Nothing is deleted after a failure.** Any error after the printer answered `STOR` with
  `150` is [`Error::UploadIncomplete`](../../error/index.md#error) wrapping the cause: a file may remain at
  `remote_path`, and an earlier file there is gone. An error before that (the size limit,
  `PASV`, a refused `STOR`) is returned as it is, and the card is unchanged.

  The source is read into one heap buffer of `FTPS_UPLOAD_CHUNK_SIZE` bytes (64 KiB).

- <span id="ftps-upload-file"></span>`async fn upload_file(&mut self, remote_path: &str, data: &[u8]) -> Result<(), Error>` — [`Error`](../../error/index.md#error)

  Uploads a binary payload directly to MicroSD card storage.

  A thin wrapper over [`upload_from`](#ftps) with the slice as the source; see
  it for the flush, close and `SIZE` behaviour and the transfer limit.

- <span id="ftps-download-file"></span>`async fn download_file(&mut self, remote_path: &str) -> Result<Vec<u8>, Error>` — [`Error`](../../error/index.md#error)

  Downloads the contents of a remote file from MicroSD storage via the RETR command.

  Negotiates a passive data channel, retrieves the binary payload, and returns the raw
  bytes. Unconditionally verifies the downloaded length against the `SIZE` command after
  transfer completes — a clean `226` reply alone doesn't prove the data channel didn't
  close early [REF-FTPS-CONN].

- <span id="ftps-download-file-each"></span>`async fn download_file_each(&mut self, remote_path: &str, sink: impl FnMut(&[u8]) -> Result<(), Error>) -> Result<u64, Error>` — [`Error`](../../error/index.md#error)

  Downloads a remote file like [`download_file`](#ftps), handing each read to `sink` as it arrives, and returns the byte count.

  Nothing is collected, so a file larger than the heap can be written out as it arrives.
  The same `SIZE` recheck runs once the transfer ends, so treat what `sink` received as
  provisional until this returns `Ok`.

  **An error from `sink` ends this session**, as a full buffer does for
  [`download_prefix`](#ftps): the printer can only be stopped mid-file with
  an RST, after which it closes the control connection. The client is left poisoned and
  `PrinterClient::ftps()` reconnects. The sink's error is returned. Reaching
  [`MAX_TRANSFER_BYTES`](../index.md#max-transfer-bytes) stops the transfer the same way.

  # Errors

  As for `download_file`, plus the sink's own error.

- <span id="ftps-download-prefix"></span>`async fn download_prefix(&mut self, remote_path: &str, buf: &mut [u8]) -> Result<usize, Error>` — [`Error`](../../error/index.md#error)

  Reads the first `buf.len()` bytes of a remote file into `buf`, then stops the transfer.

  Returns the number of bytes read: `buf.len()`, or fewer when the file is shorter. Built for
  reading a job's `.3mf` from the front, where Bambu Studio and OrcaSlicer put the plate
  images, without transferring the rest of a file that can be tens of MB. The caller owns
  `buf`, so it decides where those bytes live.

  **A full `buf` ends this session.** The printer has no `REST` or `ABOR` (both `502` on a
  P1S) and answers a FIN on the data channel by sending the rest of the file; only an RST
  stops it, after which it closes the control connection too (GitHub issue #629). So once
  `buf` is full the data channel ends with an RST ([`RawStreamFactory::abort_on_drop`](../../io/index.md#rawstreamfactory)), no
  further command is sent, and the client is left poisoned
  ([`is_poisoned`](#ftps)): every later call fails, and `PrinterClient::ftps()`
  reconnects. This holds for a file of exactly `buf.len()` bytes too, since its end can't be
  seen without reading past it.

  When the file ends before `buf` is full, the transfer completes normally (`226`, or the
  `426` [`download_file`](#ftps) also accepts) and the session stays usable.
  There is no `SIZE` recheck: a partial read has nothing to compare against.

  # Errors

  [`Error::InvalidArgument`](../../error/index.md#error) for an empty `buf`, before anything is sent.

- <span id="ftps-read-front-members"></span>`async fn read_front_members<'b, const N: usize>(&mut self, remote_path: &str, buf: &'b mut [u8], names: [&str; N]) -> Result<[Option<&'b [u8]>; N], Error>` — [`Error`](../../error/index.md#error)

  Reads named members from the front of a remote `.3mf` into `buf`, stopping once they're found.

  For a job's plate and pick images: pass names from
  [`plate_image_member`](../project/index.md#plate-image-member) and
  [`pick_image_member`](../project/index.md#pick-image-member). Each result is a slice of
  `buf` holding that member's bytes, or `None` when the archive's front section has no such
  member; see [`front_members`](../project/index.md#front-members) for the layout this
  relies on. The caller owns `buf`, so it decides where the bytes live and caps how much is
  read; a member is never returned cut short.

  The read stops at the end of the last requested member, or the end of the front section,
  so `buf` needs room for everything up to there: about 36 KB for plate 1's images on a
  typical single-plate file, more for later plates (every plate's `plate_N.png` comes before
  any plate's `pick_N.png`).

  **This usually ends the session**, like [`download_prefix`](#ftps): the
  read stops before the end of the file, so the client is left poisoned and
  `PrinterClient::ftps()` reconnects.

  # Errors

  - [`Error::InvalidArgument`](../../error/index.md#error) for an empty `buf` (before anything is sent), or a `buf` too
    small to reach the requested members.
  - [`Error::InvalidProjectFile`](../../error/index.md#error) when the file isn't the slicers' layout, or ends inside
    its front section.
  - Anything [`download_prefix`](#ftps) returns.

- <span id="ftps-read-job-prefix"></span>`async fn read_job_prefix<'b>(&mut self, remote_path: &str, buf: &'b mut [u8]) -> Result<JobPrefix<'b>, Error>` — [`JobPrefix`](../project/index.md#jobprefix), [`Error`](../../error/index.md#error)

  Reads the start of a remote `.3mf` into `buf` until its list of plate G-code is complete, returning the bytes and the list.

  The list is [`gcode_plates`](../project/index.md#gcode-plates)': exactly one plate
  there is the plate being printed. Every plate image comes before the list, so
  [`front_members`](../project/index.md#front-members) over the returned bytes yields any
  plate's images with no second read. About 30–55 KB on the files measured.

  **This usually ends the session**, like [`download_prefix`](#ftps).

  # Errors

  As [`read_front_members`](#ftps): [`Error::InvalidArgument`](../../error/index.md#error) for an
  empty `buf` or one too small to reach the end of the list, and
  [`Error::InvalidProjectFile`](../../error/index.md#error) for a file the walk can't follow or one that ends inside it.

- <span id="ftps-create-directory"></span>`async fn create_directory(&mut self, path: &str) -> Result<(), Error>` — [`Error`](../../error/index.md#error)

  Creates a directory on the printer's MicroSD storage.

  Accepts `257`, the RFC 959 reply, and `250`, which the printer's own server sends instead
  (P1S capture, GitHub issue #613). An existing directory is refused with `550`, as
  [`Error::FtpReply`](../../error/index.md#error).

- <span id="ftps-remove-directory"></span>`async fn remove_directory(&mut self, path: &str) -> Result<(), Error>` — [`Error`](../../error/index.md#error)

  Removes an empty directory from the printer's MicroSD storage.

  Idempotent like [`delete_file`](#ftps). A non-empty directory is refused with
  [`Error::FtpReply`](../../error/index.md#error); remove its contents first.

- <span id="ftps-rename-file"></span>`async fn rename_file(&mut self, from: &str, to: &str) -> Result<(), Error>` — [`Error`](../../error/index.md#error)

  Renames a file or directory on the printer's MicroSD storage.

  Executes the standard FTP two-step rename sequence: `RNFR` (rename from)
  followed by `RNTO` (rename to).

- <span id="ftps-get-available-space"></span>`async fn get_available_space(&mut self) -> Result<u64, Error>` — [`Error`](../../error/index.md#error)

  Queries the available capacity of the MicroSD card, in bytes.

#### Trait Implementations

### `FtpsClient<S: AsyncIo>`

```rust
struct FtpsClient<S: AsyncIo> {
    // [REDACTED: Private Fields]
}
```

One implicit-FTPS control session: the TLS control stream plus the state that ends with it.

It holds no connector, factory or timer. [`Ftps`](#ftps) lends those for each use, as
[`FileTunnel`](../../file_tunnel/index.md) does for the tunnel, so a `PrinterClient`
keeps one copy of its configuration and the session can be dropped and redialed without
handing anything back. Connect with [`connect`](#ftpsclient), run operations through
[`Ftps::new`](#ftps), and end it with [`disconnect`](#ftpsclient).

**Poisoning invariant:** the control channel is a single ordered stream, and replies carry
nothing that says which command they answer. If an operation ends while the printer still
owes it a reply, a later, unrelated command would read that stale reply instead of its own.
So the session records that a reply is owed before each command is written, and clears it only
once the command's last reply is read (for a transfer, the one after the `150`). An operation
that ends in between leaves the session poisoned, however it ended: a failed read or write, a
failed data channel, a transfer [`download_prefix`](#ftps) or
[`download_file_each`](#ftps) stopped early (the printer then closes the
control connection), or **a future the caller dropped** (a timeout around the call, a losing
`select!` branch). Every operation checks first and returns [`Error::ProtocolViolation`](../../error/index.md#error) on a
poisoned session. It must be replaced: [`disconnect`](#ftpsclient) it and
[`connect`](#ftpsclient) a new one, which `PrinterClient::ftps()` does by itself.

#### Implementations

- <span id="ftpsclient-connect"></span>`async fn connect<RawIO, Tls, T>(raw_control: RawIO, tls_connector: &Tls, identity: &PrinterIdentity, timer: &T, tls_version_check: TlsVersionCheck) -> Result<Self, Error>` — [`PrinterIdentity`](../../identity/index.md#printeridentity), [`TlsVersionCheck`](#tlsversioncheck), [`Error`](../../error/index.md#error)

  Establishes the secure control channel, performs login handshakes, and configures security properties.

  **Implicit Security Handshake:**
  Prior to issuing or evaluating any standard text commands, the raw connection socket must be
  wrapped in a secure TLS session immediately upon establishment. Explicit handshakes (such as `AUTH TLS`)
  are not utilized.

  `raw_control` must already be dialed to the printer's [`FTPS_PORT`](../index.md#ftps-port).
  `tls_connector` and `timer` are only borrowed for the handshake; keep them to
  [`disconnect`](#ftpsclient) through and to build an [`Ftps`](#ftps) handle. `timer` bounds
  each login read and write (a real clock is needed for that; `DummyTimer` leaves them
  unbounded). It doesn't bound the TLS handshake, which a direct caller must race against
  its own timeout; `PrinterClient`'s connect timeout covers it.
  `tls_version_check` is normally [`TlsVersionCheck::Enforce`](#tlsversioncheck); see that type before
  choosing `Bypass`.

- <span id="ftpsclient-is-poisoned"></span>`fn is_poisoned(&self) -> bool`

  Returns true once a control-channel desync is possible; every further operation on this session fails.

  Dropping an operation's future before its last reply is read counts, as a failure does.
  `PrinterClient::ftps()` checks this and redials instead of handing a poisoned session back.

- <span id="ftpsclient-disconnect"></span>`async fn disconnect<RawIO, Tls, T>(self, tls_connector: &Tls, timer: &T)`

  Sends a QUIT command, terminates the FTP session, closes the TLS session and drops it.

  Best-effort: errors during QUIT are silently ignored since the connection is being torn
  down regardless. Consuming, so a disconnected session can't be used by mistake.
  `tls_connector` must be the one that opened the session; `timer` bounds the `QUIT`
  exchange and the close.

  After `QUIT` the TLS session is shut down properly and then dropped, in that order:
  [`TlsConnector::close`](../../io/index.md#tlsconnector) sends `close_notify` so the peer
  sees an orderly teardown rather than a truncated stream, and dropping the stream is what
  actually returns its memory — MbedTLS frees a session's record buffers in `Drop`, not in
  `close()`. On an ESP32-C6 that is ~48 KB recovered here instead of whenever the session
  itself goes out of scope (GitHub issue #293).

  A poisoned session skips `QUIT` and the close — its stream may be desynced or dead — and
  only drops the control stream (#320).

#### Trait Implementations

### `TlsVersionCheck`

```rust
enum TlsVersionCheck {
    Enforce,
    Bypass,
}
```

Whether [`FtpsClient`](#ftpsclient) checks the negotiated TLS version on models that need TLS 1.2 for FTPS.

On P2S and X2D ([`ModelQuirks::requires_ftps_tls_1_2`](../../quirks/index.md#modelquirks))
the client fails closed unless exactly TLS 1.2 was negotiated, on the control channel and on
every data channel.

#### Variants

- **`Enforce`**

  Fail closed unless TLS 1.2 was negotiated, on models that require it. The default.

- **`Bypass`**

  Skip the check and log a warning.
  
  For a backend that cannot cap the peer at TLS 1.2 (`esp-idf`, `embassy`) talking to a
  printer that offers 1.3. Safe despite failing open: `upload_file`'s and
  `download_file`'s `SIZE` rechecks catch a truncated transfer regardless; `list_directory`
  has only its line-framing check (see `src/ftps/CLAUDE.md`).

#### Trait Implementations

##### `impl Clone for TlsVersionCheck`

- <span id="tlsversioncheck-clone"></span>`fn clone(&self) -> TlsVersionCheck` — [`TlsVersionCheck`](#tlsversioncheck)

##### `impl Copy for TlsVersionCheck`

##### `impl Debug for TlsVersionCheck`

- <span id="tlsversioncheck-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for TlsVersionCheck`

- <span id="tlsversioncheck-default"></span>`fn default() -> TlsVersionCheck` — [`TlsVersionCheck`](#tlsversioncheck)

##### `impl Eq for TlsVersionCheck`

##### `impl PartialEq for TlsVersionCheck`

- <span id="tlsversioncheck-partialeq-eq"></span>`fn eq(&self, other: &TlsVersionCheck) -> bool` — [`TlsVersionCheck`](#tlsversioncheck)

