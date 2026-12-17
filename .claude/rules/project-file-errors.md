---
paths:
  - "src/error.rs"
  - "src/ftps/project.rs"
  - "src/ftps/project/**"
  - "src/ftps/client.rs"
  - "src/file_tunnel/client.rs"
  - "src/client/files.rs"
---

**A refusal caused by a `.3mf`'s own bytes is `Error::InvalidProjectFile`, on every route** (FTPS stream, file tunnel `SUB_FILE` and `mem:/`, local `UploadSource`, the front walks). That covers an archive the readers can't follow, a failed inflate, size or CRC-32, a file that ends inside its structure, unreadable markup or JSON, and a member over its own read cap. The caps (`*_MAX_BYTES`, `TUNNEL_SUB_FILE_MAX_BYTES`) are bambino's memory bounds, so going over one is the file's size, not the printer's fault. `ProtocolViolation` stays for the printer or the session misbehaving (bad frames, desync, poisoning), never for file content (#799).

**The caller's buffer is the other case:** a member that doesn't fit what is left of the caller's buffer is `InvalidArgument`, because a larger buffer fixes it. Where one check serves both, keep them apart by what set the limit: `too_large` in `src/ftps/project/slice_info/stream.rs` (cap branch vs. room branch) and `DownloadLimit` in `src/file_tunnel/client.rs` (`Cap` vs. `Buffer`). New `.3mf` readers build their errors with `violation`/`member_violation` (`src/ftps/project.rs`, `src/ftps/project/slice_info.rs`), which return `InvalidProjectFile`.
