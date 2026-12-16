---
paths:
  - "src/client/files.rs"
  - "src/ftps/client.rs"
  - "src/file_tunnel/client.rs"
  - "src/error.rs"
---

**No upload path deletes after a failure** (owner decision, #766). Not `Ftps::upload_from`, not `FileTunnelClient::upload`, not `PrinterClient::upload_file`, on either storage, and not as a pre-delete of the target name either. The upstream review behind it is in `reference/02_ftps.md` [REF-FTPS-PARTIAL-UPLOAD] and `reference/08_file_service.md` §8.4 `FILE_UPLOAD`: open-bamboo-networking and BambuStudio's send dialog never clean up, ha-bambulab leaves the file, and bambuddy deletes only after its own clean cancel, which bambino can't do (a source error poisons the FTPS session). On the tunnel a `FILE_DEL` could also remove an earlier file the printer kept, and it has no `storage` field.

Instead the failure says what may be left. Any error after the printer accepted the upload (FTPS `STOR` answered `150`, set in `open_transfer_noting`; tunnel init answered `CONTINUE`/`FILE_EXIST`, in `upload_accepting`) is wrapped in `Error::UploadIncomplete { path, may_have_replaced, cause }`; an error before that is returned unwrapped and storage is unchanged. `may_have_replaced` is always `true` over FTPS (vsFTPd truncates at `STOR`, inferred) and `true` on the tunnel only after `FILE_EXIST`. Code that branches on an upload error's kind must look through the wrapper with `Error::upload_cause()`, e.g. to tell a `TunnelReply` refusal from a transport failure.

The one exception is bambino's own scratch file: the printer-clock probe (`probe_printer_clock`) deletes `CLOCK_PROBE_PATH` after its upload, success or failure, since nothing else owns that name.
