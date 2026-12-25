#![cfg(feature = "cli")]

//! # File Tunnel Upload Test
//!
//! `files ... tunnel-upload` sends a local file through the port-6000 file tunnel with the
//! library's own upload code, and can stop part-way so that a second run may be asked to resume.
//! It prints what issue #852 needs: the init reply's `offset`, the `file_md5` that was sent, the
//! MD5 of the whole file and the printer's final `result`. No printer has been seen answering
//! with a non-zero offset, so whether an interrupted upload leads to one is part of the question,
//! and so is whether the way it was interrupted matters (`--on-stop`).

use std::path::Path;
use std::time::Instant;

use bambino::client::dummy::{DummyFactory, DummyRawIo, DummyTls};
use bambino::client::{PrinterClient, UploadSource};
use bambino::file_tunnel::{
    FILE_TUNNEL_PORT, UploadMd5, UploadTestOptions, UploadTrace, result_name,
};
use bambino::ftps::project::{ProjectReadOptions, read_project};
use bambino::io::tokio::TokioRawStreamFactory;
use bambino::io::{AsyncIo, RawStreamFactory, TimerProvider, TlsConnector, TlsVersions};
use bambino::{Error, PrinterModel};
use clap::ValueEnum;

use crate::connection::Target;
use crate::error::CliError;
use crate::storage::{FileSource, MAP_BUFFER_BYTES, describe_sliced_for};
use crate::trust::build_cli_tls_connector;

/// Bytes read at a time to compute the local file's MD5.
const HASH_CHUNK_BYTES: usize = 64 * 1024;

/// How `--stop-after` ends the upload.
#[derive(Clone, Copy, ValueEnum, Debug, PartialEq, Eq)]
pub(crate) enum OnStop {
    /// Close the connection without telling the printer, as a lost network would
    Drop,
    /// Send TASK_CANCEL first, as Bambu Studio's file browser does
    Cancel,
}

/// Which bytes a resumed upload's MD5 covers.
#[derive(Clone, Copy, ValueEnum, Debug, PartialEq, Eq)]
pub(crate) enum Md5Form {
    /// The whole file: what the library sends, after open-bamboo-networking
    WholeFile,
    /// Only the bytes from the printer's offset on, after Bambu Studio's unused upload code
    FromOffset,
}

/// `files ... tunnel-upload` arguments.
#[derive(clap::Args, Debug)]
pub(crate) struct TunnelUploadArgs {
    local_path: String,
    /// The file's name on the printer
    name: String,
    /// Storage label, one of those the printer lists
    #[arg(long, value_name = "LABEL", default_value = "emmc")]
    storage: String,
    /// Stop at the first chunk that starts at or after this many bytes of the file
    #[arg(long, value_name = "BYTES", value_parser = clap::value_parser!(u64).range(1..))]
    stop_after: Option<u64>,
    /// What to do when --stop-after stops the upload
    #[arg(
        long,
        value_enum,
        value_name = "HOW",
        default_value = "drop",
        requires = "stop_after"
    )]
    on_stop: OnStop,
    /// Which bytes the MD5 of a resumed upload covers; both agree unless the printer resumes
    #[arg(long, value_enum, value_name = "FORM", default_value = "whole-file")]
    md5: Md5Form,
}

/// The inner source, failing once a read starts at or past the stop.
struct StopSource<S> {
    inner: S,
    stop_after: Option<u64>,
    stopped: bool,
}

impl<S: UploadSource> UploadSource for StopSource<S> {
    fn len(&self) -> u64 {
        self.inner.len()
    }

    async fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, Error> {
        if self.stop_after.is_some_and(|stop| offset >= stop) {
            self.stopped = true;
            return Err(Error::InvalidState("--stop-after reached".into()));
        }
        self.inner.read_at(offset, buf).await
    }
}

/// The lowercase hex MD5 of everything in `source`.
async fn whole_file_md5(source: &mut impl UploadSource) -> Result<String, Error> {
    let mut digest = md5::Context::new();
    let mut buf = vec![0u8; HASH_CHUNK_BYTES];
    let mut offset = 0;
    loop {
        let n = source.read_at(offset, &mut buf).await?;
        if n == 0 {
            return Ok(format!("{:x}", digest.finalize()));
        }
        digest.consume(&buf[..n]);
        offset += n as u64;
    }
}

/// A tunnel `result` with its name, or `none` when no reply carried one.
fn describe_result(result: Option<i64>) -> String {
    match result {
        None => String::from("none received"),
        Some(code) => match result_name(code) {
            Some(name) => format!("{code} ({name})"),
            None => code.to_string(),
        },
    }
}

/// The lines that answer #852, from what the upload recorded.
fn report(trace: &UploadTrace, whole_md5: &str, form: Md5Form) -> String {
    let or_none = |value: Option<String>| value.unwrap_or_else(|| String::from("none"));
    let sent_md5 = match (&trace.file_md5, trace.offset) {
        (None, _) => String::from("not sent (it goes with the last chunk)"),
        (Some(md5), Some(0)) => format!("{md5} (covers the whole file)"),
        (Some(md5), _) if form == Md5Form::WholeFile => format!("{md5} (covers the whole file)"),
        (Some(md5), _) => format!("{md5} (covers only the bytes from the offset on)"),
    };
    format!(
        "init result:    {}\ninit offset:    {}\nchunk size:     {}\nsent up to:     {}\n\
         file_md5 sent:  {sent_md5}\nwhole-file MD5: {whole_md5}\nfinal result:   {}",
        describe_result(trace.init_result),
        or_none(trace.offset.map(|n| format!("{n} bytes"))),
        or_none(trace.chunk_size_kib.map(|n| format!("{n} KiB"))),
        or_none(trace.sent_to.map(|n| format!("{n} bytes"))),
        describe_result(trace.final_result),
    )
}

/// What a finished exchange says about #852.
fn conclusion(trace: &UploadTrace, form: Md5Form) -> &'static str {
    const MD5_COMPARE_ERR: i64 = 23;
    match (trace.offset, trace.final_result, form) {
        (Some(0), Some(_), _) => {
            "The printer asked for the whole file (offset 0), so it did not resume, and this run \
             says nothing about which MD5 it expects."
        }
        (Some(_), Some(0), Md5Form::WholeFile) => {
            "The printer resumed and accepted the MD5 of the whole file."
        }
        (Some(_), Some(0), Md5Form::FromOffset) => {
            "The printer resumed and accepted the MD5 of only the bytes from the offset on."
        }
        (Some(_), Some(MD5_COMPARE_ERR), Md5Form::WholeFile) => {
            "The printer resumed and rejected the MD5 of the whole file. Repeat both steps with \
             --md5 from-offset."
        }
        (Some(_), Some(MD5_COMPARE_ERR), Md5Form::FromOffset) => {
            "The printer resumed and rejected the MD5 of only the bytes from the offset on."
        }
        (Some(_), Some(_), _) => {
            "The printer resumed, but the upload ended with an error that isn't about the MD5, so \
             this run says nothing about which MD5 it expects."
        }
        _ => "The exchange did not finish, so it says nothing about which MD5 the printer expects.",
    }
}

/// Uploads `source`, printing the exchange; a requested stop is a success.
async fn upload<Raw, Tls, Factory, Timer, TunnelRaw, TunnelTls, TunnelFactory>(
    printer: &mut PrinterClient<
        Raw,
        Tls,
        Factory,
        Timer,
        DummyRawIo,
        DummyTls,
        DummyFactory,
        TunnelRaw,
        TunnelTls,
        TunnelFactory,
    >,
    args: &TunnelUploadArgs,
    mut source: impl UploadSource,
) -> Result<UploadTrace, CliError>
where
    Raw: AsyncIo,
    Tls: TlsConnector<Raw>,
    Factory: RawStreamFactory<Raw>,
    Timer: TimerProvider,
    TunnelRaw: AsyncIo,
    TunnelTls: TlsConnector<TunnelRaw>,
    TunnelFactory: RawStreamFactory<TunnelRaw>,
{
    let len = source.len();
    if let Some(stop) = args.stop_after.filter(|&stop| stop >= len) {
        return Err(CliError::InvalidArgs(format!(
            "--stop-after {stop} is not inside the file, which has {len} bytes"
        )));
    }
    let whole_md5 = whole_file_md5(&mut source).await?;

    let mut tunnel = printer.file_tunnel().await?;
    let storages = tunnel.media_ability().await?;
    println!("Storages: {}", storages.join(", "));
    if !storages.contains(&args.storage) {
        return Err(CliError::InvalidArgs(format!(
            "the printer lists no storage '{}'; pass one it lists with --storage",
            args.storage
        )));
    }

    println!(
        "Uploading {len} bytes as '{}' to {}...",
        args.name, args.storage
    );
    let options = UploadTestOptions {
        md5: match args.md5 {
            Md5Form::WholeFile => UploadMd5::WholeFile,
            Md5Form::FromOffset => UploadMd5::FromOffset,
        },
        cancel_on_source_error: args.on_stop == OnStop::Cancel,
    };
    let mut trace = UploadTrace::default();
    let mut source = StopSource {
        inner: source,
        stop_after: args.stop_after,
        stopped: false,
    };
    let started = Instant::now();
    let result = tunnel
        .upload_traced(&args.storage, &args.name, &mut source, options, &mut trace)
        .await;
    println!(
        "Ended after {:.2}s.\n\n{}\n",
        started.elapsed().as_secs_f64(),
        report(&trace, &whole_md5, args.md5)
    );

    if !source.stopped {
        println!("{}", conclusion(&trace, args.md5));
        result?;
        if args.stop_after.is_some() {
            println!("The last chunk started before --stop-after, so the upload was not stopped.");
        }
        return Ok(trace);
    }
    if tunnel.is_poisoned() {
        println!("Stopped; dropping the connection without telling the printer.");
    } else {
        // Also gives the printer time to read the cancel before the connection closes.
        match tunnel.media_ability().await {
            Ok(_) => println!("Stopped; TASK_CANCEL was sent, and the printer still answers."),
            Err(e) => {
                println!("Stopped; TASK_CANCEL was sent, but the next request failed: {e}");
            }
        }
    }
    println!("Run the command again without --stop-after to see whether the printer resumes.");
    Ok(trace)
}

/// Refuses to store a `.3mf` that wasn't sliced for `model`, as every other upload of one does.
///
/// The command starts no print, but the file stays listed on the printer's screen
/// (`.claude/rules/sliced-model-check.md`).
async fn check_sliced_for(
    name: &str,
    source: impl UploadSource,
    model: PrinterModel,
) -> Result<(), CliError> {
    if !name.to_ascii_lowercase().ends_with(".3mf") {
        return Ok(());
    }
    let mut buf = vec![0u8; MAP_BUFFER_BYTES];
    let read = read_project(
        source,
        &ProjectReadOptions::default().sliced_for(),
        &mut buf,
    )
    .await?;
    let sliced_for = read.sliced_for()?;
    let accepted = sliced_for
        .as_deref()
        .is_some_and(|id| model.quirks().accepts_sliced_for(id));
    if accepted {
        return Ok(());
    }
    Err(CliError::InvalidArgs(format!(
        "the file was sliced for {}, which this printer ({model}) does not accept; slice one for \
         this printer",
        describe_sliced_for(sliced_for.as_deref())
    )))
}

/// Uploads a local file through the printer's file tunnel.
pub(crate) async fn run(target: &Target, args: &TunnelUploadArgs) -> Result<(), CliError> {
    let mut source = FileSource::open(Path::new(&args.local_path))?;
    let tls = build_cli_tls_connector(TlsVersions::Default)?;
    let mut printer = target
        .printer()?
        .with_file_tunnel(tls, TokioRawStreamFactory);
    check_sliced_for(&args.name, &mut source, printer.model()).await?;
    println!("Connecting to the file tunnel on port {FILE_TUNNEL_PORT}...");
    let result = upload(&mut printer, args, source).await;
    // A session left waiting for chunks is dropped here without a TLS close.
    printer.disconnect_file_tunnel().await;
    result.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::common::client::{spawn_broker, test_identity};
    use crate::common::io::{DummyTlsConnector, QueueFactory};
    use serde_json::{Value, json};
    use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};
    use tokio::task::JoinHandle;

    const LOGIN: u32 = 0x0101_013F;
    const LOGIN_ACK: u32 = 0x0001_013F;
    const REPLY: u32 = 0x0002_013F;

    async fn write_reply(server: &mut DuplexStream, magic: u32, payload: &[u8]) {
        let mut frame = (payload.len() as u32).to_le_bytes().to_vec();
        frame.extend_from_slice(&magic.to_le_bytes());
        frame.extend_from_slice(&[0; 8]);
        frame.extend_from_slice(payload);
        let _ = server.write_all(&frame).await;
    }

    /// Serves one session whose upload init answers `offset` in 1 KiB chunks and whose last chunk
    /// gets `final_result`; returns every request's JSON after the setup.
    async fn serve(mut server: DuplexStream, offset: u64, final_result: i64) -> Vec<Value> {
        let mut requests = Vec::new();
        let mut header = [0u8; 16];
        while server.read_exact(&mut header).await.is_ok() {
            let len = u32::from_le_bytes(header[0..4].try_into().unwrap()) as usize;
            let mut payload = vec![0u8; len];
            server.read_exact(&mut payload).await.expect("a payload");
            if header[4..8] == LOGIN.to_le_bytes() {
                write_reply(&mut server, LOGIN_ACK, &[0; 4]).await;
                continue;
            }
            let end = payload.windows(2).position(|w| w == b"\n\n");
            let request: Value =
                serde_json::from_slice(&payload[..end.unwrap_or(len)]).expect("JSON");
            let (command, req) = (&request["cmdtype"], &request["req"]);
            let answer = if command.is_null() {
                Some((0, json!({})))
            } else if command == 7 {
                Some((0, json!({"storage": ["emmc", "udisk"]})))
            } else if command == 5 && req["total"].is_u64() {
                Some((1, json!({"chunk_size": 1, "offset": offset})))
            } else if command == 5 && req["file_md5"].is_null() {
                None
            } else if command == 5 {
                Some((final_result, json!({})))
            } else {
                Some((0, json!({})))
            };
            if let Some((result, reply)) = answer {
                let reply = json!({
                    "cmdtype": command, "sequence": request["sequence"],
                    "result": result, "reply": reply,
                });
                write_reply(&mut server, REPLY, &serde_json::to_vec(&reply).unwrap()).await;
            }
            if !command.is_null() {
                requests.push(request);
            }
        }
        requests
    }

    fn args(stop_after: Option<u64>, on_stop: OnStop, md5: Md5Form) -> TunnelUploadArgs {
        TunnelUploadArgs {
            local_path: String::new(),
            name: "test.gcode.3mf".into(),
            storage: "emmc".into(),
            stop_after,
            on_stop,
            md5,
        }
    }

    /// Uploads 3000 bytes to [`serve`]; returns the outcome and the requests.
    async fn run_against(
        args: &TunnelUploadArgs,
        offset: u64,
        final_result: i64,
    ) -> (Result<UploadTrace, CliError>, Vec<Value>) {
        let (stream, server): (_, JoinHandle<Vec<Value>>) =
            spawn_broker(move |s| serve(s, offset, final_result));
        let factory = QueueFactory::default();
        factory.push(stream);
        let mut printer =
            PrinterClient::new(DummyTls, DummyFactory, test_identity(PrinterModel::P2S))
                .with_file_tunnel(DummyTlsConnector, factory);
        let result = upload(&mut printer, args, &data()[..]).await;
        drop(printer);
        (result, server.await.expect("server"))
    }

    fn data() -> Vec<u8> {
        (0..3000usize).map(|i| (i % 253) as u8).collect()
    }

    #[tokio::test]
    async fn a_stop_drops_or_cancels() {
        for (on_stop, cancels) in [(OnStop::Drop, false), (OnStop::Cancel, true)] {
            let args = args(Some(1500), on_stop, Md5Form::WholeFile);
            let (result, requests) = run_against(&args, 0, 0).await;
            let trace = result.expect("a requested stop is a success");
            // The chunk that holds byte 1500 goes out whole.
            assert_eq!(trace.sent_to, Some(2048));
            assert_eq!((trace.file_md5, trace.final_result), (None, None));
            let commands: Vec<_> = requests.iter().map(|r| r["cmdtype"].clone()).collect();
            let expected = if cancels {
                vec![7, 5, 5, 5, 4096, 7]
            } else {
                vec![7, 5, 5, 5]
            };
            assert_eq!(commands, expected, "{on_stop:?}");
        }
    }

    #[tokio::test]
    async fn a_resumed_upload_reports_the_offset_and_both_md5s() {
        let data = data();
        for (form, covered) in [
            (Md5Form::WholeFile, &data[..]),
            (Md5Form::FromOffset, &data[2048..]),
        ] {
            let args = args(None, OnStop::Drop, form);
            let (result, requests) = run_against(&args, 2048, 0).await;
            let trace = result.expect("uploaded");
            let sent = format!("{:x}", md5::compute(covered));
            assert_eq!(requests.last().unwrap()["req"]["file_md5"], sent);
            let whole = format!("{:x}", md5::compute(&data));
            let text = report(&trace, &whole, form);
            for expected in [
                "init offset:    2048 bytes",
                &format!("file_md5 sent:  {sent}"),
                &format!("whole-file MD5: {whole}"),
                "final result:   0 (SUCCESS)",
            ] {
                assert!(text.contains(expected), "{expected} not in:\n{text}");
            }
            assert!(conclusion(&trace, form).contains("resumed and accepted"));
        }
    }

    #[tokio::test]
    async fn a_rejected_md5_is_an_error() {
        let args = args(None, OnStop::Drop, Md5Form::WholeFile);
        let (result, _) = run_against(&args, 1024, 23).await;
        let error = result.expect_err("23 is a failure").to_string();
        assert!(error.contains("MD5_COMPARE_ERR"), "{error}");
    }

    #[tokio::test]
    async fn a_3mf_that_names_no_accepted_model_is_refused() {
        for (name, passes) in [("a.gcode.3MF", false), ("a.bin", true)] {
            let checked = check_sliced_for(name, &data()[..], PrinterModel::P2S).await;
            assert_eq!(checked.is_ok(), passes, "{name}: {checked:?}");
        }
    }

    /// Offset 0 is no resume, whatever the final result was.
    #[test]
    fn only_a_resumed_upload_settles_anything() {
        let mut trace = UploadTrace::default();
        trace.offset = Some(0);
        trace.final_result = Some(0);
        assert!(conclusion(&trace, Md5Form::WholeFile).contains("says nothing"));
        trace.offset = Some(1024);
        assert!(conclusion(&trace, Md5Form::WholeFile).contains("accepted"));
        trace.final_result = Some(23);
        assert!(conclusion(&trace, Md5Form::WholeFile).contains("rejected"));
        trace.final_result = Some(22);
        assert!(conclusion(&trace, Md5Form::WholeFile).contains("isn't about the MD5"));
        trace.final_result = None;
        assert!(conclusion(&trace, Md5Form::WholeFile).contains("did not finish"));
    }

    #[tokio::test]
    async fn nothing_is_uploaded_to_an_unlisted_storage_or_with_a_stop_past_the_end() {
        let mut unlisted = args(None, OnStop::Drop, Md5Form::WholeFile);
        unlisted.storage = "sdcard".into();
        let past_the_end = args(Some(3000), OnStop::Drop, Md5Form::WholeFile);
        for args in [unlisted, past_the_end] {
            let (result, requests) = run_against(&args, 0, 0).await;
            assert!(matches!(result, Err(CliError::InvalidArgs(_))));
            assert!(requests.iter().all(|r| r["cmdtype"] == 7), "{requests:?}");
        }
    }
}
