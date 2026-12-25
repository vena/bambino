//! # UNIX Directory Listing Parsing Engine for FTPS
//!
//! Decodes raw UNIX-style directory listings emitted by the printer's onboard vsFTPd server
//! over passive data channels. Employs whitespace-insensitive tokenization to handle
//! variable-width column padding and embeds robust temporal rollover heuristics.

#[cfg(not(feature = "std"))]
use alloc::string::{String, ToString};
#[cfg(not(feature = "std"))]
use alloc::vec::Vec;

/// Maximum number of entries [`parse_unix_listing`] will return from one `LIST` payload.
///
/// The raw payload is already bounded by `FTPS_MAX_TRANSFER_BYTES` (512 MiB), but that cap is one
/// level upstream of the allocation that matters here: a listing of millions of ~20-byte lines
/// fits inside it and still expands into tens of millions of `FtpFile`s, each carrying its own
/// heap `String` — a larger and far more fragmented footprint than the bytes it came from, and on
/// no_std/Embassy the resulting exhaustion is the uncatchable `alloc_error_handler` abort, not a
/// `Result`. Mirrors `FTP_MAX_RESPONSE_LINES`' role on the control channel. Set well above any
/// plausible real printer directory (the microSD holds thousands of files, not millions).
pub const FTP_MAX_LISTING_ENTRIES: usize = 65_536;

/// Standardized representation of an entry retrieved from physical printer storage.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FtpFile {
    /// The parsed file or directory name, exactly as reported by the raw `LIST` line
    /// — recovered via `SplitWhitespace::remainder()` rather than re-tokenizing
    /// and rejoining with a single space, so internal runs of multiple consecutive spaces
    /// round-trip exactly and remain usable as-is in `delete_file`/`download_file`. Leading and
    /// trailing spaces are kept too; only the one separator before the name is dropped.
    pub name: String,
    /// Identifies directory nodes versus standard data payloads.
    pub is_dir: bool,
    /// Absolute size of the file, in bytes.
    pub size: u64,
    /// Modification time. `second` is always 0 (`LIST` has no seconds), and so are `hour` and
    /// `minute` when the line gave a year instead of a time. The year is taken verbatim from the
    /// wire when the listing carried one, otherwise inferred against the [`CurrentDateTime`]
    /// reference (see `year_is_inferred`). Comparable with a [`modification_time`] result.
    ///
    /// [`modification_time`]: crate::ftps::Ftps::modification_time
    pub modified: FtpTimestamp,
    /// `true` when `modified.year` was inferred from the [`CurrentDateTime`] reference (the wire's
    /// HH:MM-recent-file format, ambiguous by design; see `parse_unix_listing`'s doc comment),
    /// `false` when the wire reported an explicit `YYYY` directly. `year`'s rollover math always
    /// lands within one year of `reference_year` for an inferred entry by construction, so it
    /// can never itself look implausible even when the reference is wrong. This flag is the only
    /// honest signal available without an independent probe like `bambino-cli`'s
    /// `files clock-check`.
    pub year_is_inferred: bool,
}

/// The earliest year accepted in a file's timestamp, from `LIST` or `MDTM`.
///
/// A card can hold files written elsewhere: FAT dates start at 1980, and a device with an unset
/// clock can leave 1970 (#885).
const MIN_FILE_YEAR: i32 = 1970;

/// How far ahead of the reference a listing entry may be and still be placed in the year after it.
///
/// A chosen margin that covers the 42 hours a P1S was seen listing files ahead of its clock
/// (#643), not a measured limit of the server's window. It is kept short for a reference that
/// runs ahead of the printer's clock: see the rollover in `parse_listing_line`.
const MAX_NEXT_YEAR_AHEAD_MINUTES: i64 = 3 * 1440;

/// Three-letter month abbreviations, in calendar order.
const MONTH_ABBREVIATIONS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Converts a 3-letter month abbreviation (any case) into a calendar month index.
fn parse_month(month: &str) -> Option<u8> {
    MONTH_ABBREVIATIONS
        .iter()
        .position(|m| m.eq_ignore_ascii_case(month))
        .map(|i| i as u8 + 1)
}

/// Returns the number of days in a given calendar month, leap-year-aware for February.
fn days_in_month(month: u8, year: i32) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let is_leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if is_leap { 29 } else { 28 }
        }
        _ => 31,
    }
}

/// Splits the next whitespace-delimited token off the front of `s`, returning
/// `(token, remainder)`. Unlike `str::split_whitespace()`, callers retain a real `&str`
/// slice into the original string at every step, so the untouched tail (e.g. everything
/// after the Nth column) can be sliced out verbatim — preserving any internal multi-space
/// runs — instead of losing that spacing by re-tokenizing and rejoining with `.join(" ")`.
fn next_token(s: &str) -> Option<(&str, &str)> {
    let trimmed = s.trim_start();
    if trimmed.is_empty() {
        return None;
    }
    let end = trimmed
        .find(|c: char| c.is_whitespace())
        .unwrap_or(trimmed.len());
    Some((&trimmed[..end], &trimmed[end..]))
}

/// Takes the next token off `rest` (see [`next_token`]), advancing `rest` past it.
fn take<'a>(rest: &mut &'a str) -> Option<&'a str> {
    let (token, remainder) = next_token(rest)?;
    *rest = remainder;
    Some(token)
}

/// An absolute file modification time as reported by the `MDTM` command, to one-second resolution.
///
/// Unlike everything derived from a `LIST` line, this carries an explicit four-digit year straight
/// off the wire, with no reference clock and no inference. It is still the printer's *own* notion of
/// when the file was written, so an unsynced printer yields a confidently-wrong absolute timestamp
/// rather than an ambiguous one; `MDTM` removes the reconstruction, not the clock skew.
///
/// See [`Ftps::modification_time`](crate::ftps::Ftps::modification_time), which returns
/// `None` when the printer's firmware doesn't implement the command.
///
/// Ordered chronologically (fields compare year first, second last).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FtpTimestamp {
    /// Four-digit calendar year, as reported.
    pub year: i32,
    /// Calendar month (1-12).
    pub month: u8,
    /// Day of month (1-31).
    pub day: u8,
    /// Hour (0-23).
    pub hour: u8,
    /// Minute (0-59).
    pub minute: u8,
    /// Second (0-59).
    pub second: u8,
}

/// Parses an `MDTM` reply body (`YYYYMMDDHHMMSS`) into an [`FtpTimestamp`].
///
/// Returns `None` when the body isn't exactly 14 ASCII digits or the fields fall outside a valid
/// calendar date. The reply comes from the printer and is untrusted, same as a `LIST` line. Any
/// fractional-second suffix RFC 3659 permits (`.sss`) is ignored.
pub fn parse_mdtm_timestamp(body: &str) -> Option<FtpTimestamp> {
    let digits = body.trim();
    // RFC 3659 allows an optional fractional-second suffix; the integral part is all we keep.
    let digits = digits.split('.').next()?;
    if digits.len() != 14 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }

    let year = digits[0..4].parse::<i32>().ok()?;
    let month = digits[4..6].parse::<u8>().ok()?;
    let day = digits[6..8].parse::<u8>().ok()?;
    let hour = digits[8..10].parse::<u8>().ok()?;
    let minute = digits[10..12].parse::<u8>().ok()?;
    let second = digits[12..14].parse::<u8>().ok()?;

    // Same range discipline `parse_unix_listing` applies to LIST fields, including the
    // leap-year-aware month length.
    if !(MIN_FILE_YEAR..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || day < 1
        || day > days_in_month(month, year)
        || hour > 23
        || minute > 59
        // Leap seconds: RFC 3659 timestamps are UTC, where 60 is representable.
        || second > 60
    {
        return None;
    }

    Some(FtpTimestamp {
        year,
        month,
        day,
        hour,
        minute,
        second,
    })
}

/// The printer's own wall-clock time, used as the reference for `parse_unix_listing`'s year-rollover heuristic.
///
/// This must be the **printer's** believed current time, not the host's. vsFTPd decides whether
/// to emit `HH:MM` or `YYYY` in a `LIST` line by comparing each file's mtime against the printer's
/// clock, so that clock is the only reference against which an omitted year can be recovered.
/// Bambu printers in LAN mode frequently never sync time; their clock restarts from a fixed base
/// on every boot, so it reads months stale. Passing host time to such a printer stamps every
/// year-omitted entry with the wrong year, and not even consistently wrong, because the rollover
/// comparison below then fires on an arbitrary subset of entries.
///
/// Recover it by uploading a throwaway file and asking
/// [`Ftps::modification_time`](crate::ftps::Ftps::modification_time) for its mtime:
/// the printer stamps the file from its own clock as it writes, and `MDTM` reports that stamp with
/// an explicit four-digit year, so the reply is the printer's current time outright. `bambino-cli`'s
/// `files clock-check` does exactly this.
///
/// Where the firmware doesn't implement `MDTM`, the same probe read back through `LIST` gives only
/// a partial answer: month/day/HH:MM come off the printer's clock no matter what reference is
/// passed here, but the year is whatever that reference supplied. An unsynced printer typically
/// reads months behind real time. Host time is a fine fallback when the printer's clock is
/// unknown, and [`FtpFile::year_is_inferred`] marks every entry whose year came from this
/// reference rather than from the wire.
///
/// Note the limit of what this buys: it is the printer's *current* time, not evidence of when any
/// given file was actually written. Every timestamp FTPS reports, whether reconstructed from
/// `LIST` or read outright via `MDTM`, is what the printer believed when it wrote the file, so a
/// clock that was wrong then is still wrong now. A better reference makes the reconstruction more
/// likely to be right, never authoritative.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrentDateTime {
    /// The printer's calendar year.
    pub year: i32,
    /// The printer's month (1-12).
    pub month: u8,
    /// The printer's day of month (1-31).
    pub day: u8,
    /// The printer's hour (0-23).
    pub hour: u8,
    /// The printer's minute (0-59).
    pub minute: u8,
}

impl CurrentDateTime {
    /// A reference clock at the given calendar time.
    #[must_use]
    pub const fn new(year: i32, month: u8, day: u8, hour: u8, minute: u8) -> Self {
        Self {
            year,
            month,
            day,
            hour,
            minute,
        }
    }

    /// The host's current UTC time — a fallback reference when the printer's clock is unknown.
    ///
    /// Prefer the printer's own clock (see the type's doc comment); entries whose year came from
    /// this reference are flagged with [`FtpFile::year_is_inferred`].
    #[cfg(feature = "std")]
    #[must_use]
    pub fn now_utc() -> Self {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let days = (secs / 86_400) as i64;
        let secs_of_day = secs % 86_400;
        let (year, month, day) = civil_from_days(days);
        Self::new(
            year,
            month,
            day,
            (secs_of_day / 3600) as u8,
            (secs_of_day % 3600 / 60) as u8,
        )
    }

    /// This reference as a timestamp at second 0, for comparing against parsed entries.
    fn as_timestamp(self) -> FtpTimestamp {
        FtpTimestamp {
            year: self.year,
            month: self.month,
            day: self.day,
            hour: self.hour,
            minute: self.minute,
            second: 0,
        }
    }
}

/// Converts days since 1970-01-01 to a proleptic Gregorian `(year, month, day)`.
///
/// Howard Hinnant's `civil_from_days` (<https://howardhinnant.github.io/date_algorithms.html>).
fn civil_from_days(days: i64) -> (i32, u8, u8) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = (yoe + era * 400 + i64::from(month <= 2)) as i32;
    (year, month, day)
}

/// Converts a proleptic Gregorian date to days since 1970-01-01, the inverse of [`civil_from_days`].
///
/// Howard Hinnant's `days_from_civil`, from the same page.
fn days_from_civil(year: i32, month: u8, day: u8) -> i64 {
    let y = i64::from(year) - i64::from(month <= 2);
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m = i64::from(month);
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Minutes from 1970-01-01 00:00 to `t`, ignoring its seconds.
///
/// A Feb 29 in a non-leap year counts as Mar 1, which is close enough to rank a rollover candidate.
fn minutes_since_epoch(t: FtpTimestamp) -> i64 {
    days_from_civil(t.year, t.month, t.day) * 1440 + i64::from(t.hour) * 60 + i64::from(t.minute)
}

/// Returns `t` moved `secs` seconds later, carrying into the minute, hour, day, month and year.
///
/// A leap second (`second == 60`) carries like any other second.
pub(crate) fn advance_timestamp(t: FtpTimestamp, secs: u64) -> FtpTimestamp {
    let start = days_from_civil(t.year, t.month, t.day) * 86_400
        + i64::from(t.hour) * 3600
        + i64::from(t.minute) * 60
        + i64::from(t.second);
    let total = start.saturating_add(i64::try_from(secs).unwrap_or(i64::MAX));
    let (year, month, day) = civil_from_days(total.div_euclid(86_400));
    let secs_of_day = total.rem_euclid(86_400);
    FtpTimestamp {
        year,
        month,
        day,
        hour: (secs_of_day / 3600) as u8,
        minute: (secs_of_day % 3600 / 60) as u8,
        second: (secs_of_day % 60) as u8,
    }
}

/// Converts an `MDTM` reading into a `LIST` reference clock, discarding the seconds field.
///
/// This is the intended way to obtain a `CurrentDateTime`: upload a throwaway file, read its
/// mtime back with
/// [`Ftps::modification_time`](crate::ftps::Ftps::modification_time), and convert.
/// The printer stamps the file from its own clock as it writes, so the result is the printer's
/// current time, which is the reference
/// [`parse_unix_listing`]'s rollover heuristic wants.
///
/// `LIST` lines carry no seconds field, so the rollover comparison never uses one and the
/// conversion drops it. Keep the [`FtpTimestamp`] if you need second resolution.
impl From<FtpTimestamp> for CurrentDateTime {
    fn from(t: FtpTimestamp) -> Self {
        Self {
            year: t.year,
            month: t.month,
            day: t.day,
            hour: t.hour,
            minute: t.minute,
        }
    }
}

/// Parses a line-separated UNIX directory listing payload returned by `LIST`.
///
/// **Whitespace-Insensitive Delimiting:**
/// Embedded systems typically insert arbitrary, variable-width spacing gaps to line up listings.
/// Rather than relying on rigid column indexes, this implementation tokenizes columns by splitting
/// on contiguous whitespace sequences, collecting the initial 8 protocol columns, and slicing
/// the untouched remainder verbatim as the filename — preserves internal multi-space
/// runs exactly, rather than re-tokenizing and rejoining with a single space.
///
/// **Temporal Rollover Mitigation:**
/// UNIX listing formats omit the modification year and provide a timestamp (HH:MM) for a file
/// modified near the server's clock. That includes files *ahead* of it: a P1S lists entries up to
/// 42 hours later than its own clock this way. The year is rebuilt against `now`, which must carry
/// the *printer's* clock and not the host's (see [`CurrentDateTime`]). The year is `now.year`,
/// with two exceptions. It is the year before when `now.year` would put the entry more than half
/// a year ahead (e.g., a December modification date read in January). It is the year after when
/// that puts the entry no more than 3 days ahead (a January date listed before the printer's
/// New Year).
pub fn parse_unix_listing(payload: &str, now: CurrentDateTime) -> Vec<FtpFile> {
    let mut files = Vec::new();
    for line in payload.lines() {
        let Some(file) = parse_listing_line(line, now) else {
            continue;
        };
        if files.len() >= FTP_MAX_LISTING_ENTRIES {
            log::warn!(
                "LIST payload yielded more than {} entries; truncating the parsed listing",
                FTP_MAX_LISTING_ENTRIES
            );
            break;
        }
        files.push(file);
    }
    files
}

/// The columns of one `LIST` line that bambino reads, still unparsed.
struct ListingColumns<'a> {
    perms: &'a str,
    size: &'a str,
    month: &'a str,
    day: &'a str,
    time_or_year: &'a str,
    name: &'a str,
}

/// Splits one `LIST` line, without its terminator, into its columns; `None` when it has no name column.
fn split_listing_line(line: &str) -> Option<ListingColumns<'_>> {
    // Only the column whitespace before the permissions and the line terminator go: a
    // trailing space can belong to the filename (#319). The caller strips the terminator.
    let mut rest = line.trim_start();

    // Standard UNIX listings contain exactly 9 base columns:
    // [0:Perms] [1:Links] [2:Owner] [3:Group] [4:Size] [5:Month] [6:Day] [7:TimeOrYear] [8+:Name]
    let perms = take(&mut rest)?;
    for _ in 0..3 {
        take(&mut rest);
    }
    let size = take(&mut rest)?;
    let month = take(&mut rest)?;
    let day = take(&mut rest)?;
    let time_or_year = take(&mut rest)?;

    // Everything following the 8th whitespace-delimited block is the filename.
    // `rest` is a real slice into `line` at this point (see `next_token`'s doc comment),
    // so it's sliced out verbatim rather than re-tokenized and rejoined with `.join(" ")`
    // — that used to collapse any run of multiple consecutive spaces in the real filename
    // down to one, confirmed on real hardware (a P1S) to desync the reported name from the
    // printer's actual on-disk name and make `delete_file`/`download_file` silently no-op
    // (masked because `delete_file` reads a 550 for a name the listing doesn't show as
    // "already gone") when called with the reported name. Exactly one separator character is
    // stripped, not the whole whitespace run: vsftpd pads *inside* the fixed-width date column
    // and emits a single space before the name (`reference/02_ftps.md`), so any further
    // leading space — FAT keeps them — is part of the name (#319).
    let name = rest
        .strip_prefix(|c: char| c == ' ' || c == '\t')
        .unwrap_or(rest);
    if name.is_empty() {
        return None;
    }
    Some(ListingColumns {
        perms,
        size,
        month,
        day,
        time_or_year,
        name,
    })
}

/// The name column of one `LIST` line, whatever its size and date columns hold.
///
/// For asking whether an entry is there: [`parse_listing_line`] drops a line whose other
/// columns it rejects.
pub(crate) fn listing_line_name(line: &str) -> Option<&str> {
    split_listing_line(line).map(|columns| columns.name)
}

/// Parses one `LIST` line, without its terminator, into an entry; `None` for a blank or malformed line.
///
/// The per-line half of [`parse_unix_listing`], shared with
/// [`Ftps::list_directory_each`](crate::ftps::Ftps::list_directory_each), which parses
/// lines as they arrive instead of from a buffered payload.
pub(crate) fn parse_listing_line(line: &str, now: CurrentDateTime) -> Option<FtpFile> {
    let current_year = now.year;
    let now_ts = now.as_timestamp();
    let ListingColumns {
        perms,
        size,
        month: month_str,
        day: day_str,
        time_or_year,
        name,
    } = split_listing_line(line)?;
    let Ok(size) = size.parse::<u64>() else {
        return None;
    };
    let name = name.to_string();

    // Defense in depth: reject filenames containing the same command-injection-capable
    // control characters `validate_ftp_path` rejects on the way out. A caller might
    // round-trip a name returned here into another FTP command
    // (`delete_file`/`rename_file`/`download_file`) — this client can't control what
    // characters the printer's own filesystem (or a MITM'd `LIST` response) contains.
    //
    // Only the control-character half applies here. The full `validate_ftp_path` also
    // rejects `..` and a leading dash, which are properties of an unsafe *command
    // argument*, not an unsafe *name* — running them over inbound listings made a real file
    // named `-timelapse.mp4` vanish from `list_directory` with no error and no log.
    if super::protocol::validate_ftp_path_bytes(&name).is_err() {
        log::warn!("Dropping LIST entry with control characters in its name");
        return None;
    }

    let is_dir = perms.starts_with('d');
    let month = parse_month(month_str)?;
    let day = match day_str.parse::<u8>().ok() {
        Some(d) if (1..=31).contains(&d) => d,
        _ => return None,
    };

    let year_is_inferred = time_or_year.contains(':');
    // Field contains HH:MM time layout for a recent file; a YYYY line carries no time.
    let (hour, minute) = if year_is_inferred {
        let mut time_parts = time_or_year.split(':');
        let parsed_hour = time_parts.next().and_then(|h| h.parse::<u8>().ok())?;
        let parsed_minute = time_parts.next().and_then(|m| m.parse::<u8>().ok())?;
        if parsed_hour > 23 || parsed_minute > 59 {
            return None;
        }
        (parsed_hour, parsed_minute)
    } else {
        (0, 0)
    };
    // The entry's timestamp in a candidate `year`; everything else is final.
    let at = |year| FtpTimestamp {
        year,
        month,
        day,
        hour,
        minute,
        second: 0,
    };

    let mut year = current_year;
    if year_is_inferred {
        // The server shows HH:MM for an entry near its clock on either side: a P1S lists files
        // up to 42 h *ahead* of its clock this way (#643). An entry rolls back a year when
        // the year before puts it nearer the reference, which is when `current_year` would
        // put it more than half a year ahead (a December entry read in January). A tie keeps
        // `current_year`. It rolls forward only within `MAX_NEXT_YEAR_AHEAD_MINUTES` (a
        // January entry ahead of a December clock, #846), not merely when nearer: the default
        // reference is the host's clock, which can be over half a year ahead of the printer's,
        // and "nearer" would then date the printer's old files in the future. The bound only
        // narrows that: with such a reference on Dec 29-31, an old entry dated in the first
        // three days of January still lands in the next year.
        let reference = minutes_since_epoch(now_ts);
        let ahead = minutes_since_epoch(at(current_year)) - reference;
        let behind = reference - minutes_since_epoch(at(current_year - 1));
        if behind < ahead {
            year = current_year - 1;
        } else if minutes_since_epoch(at(current_year + 1)) - reference
            <= MAX_NEXT_YEAR_AHEAD_MINUTES
        {
            year = current_year + 1;
        }
    } else {
        // Field contains direct YYYY calendar year representation.
        // Sibling gap to the day/hour/minute range checks above — a parse failure
        // must reject the line, not silently default to current_year, and a parsed value
        // still needs a sanity range.
        match time_or_year.parse::<i32>() {
            Ok(y) if (MIN_FILE_YEAR..=9999).contains(&y) => year = y,
            _ => return None,
        }
    }

    // Sibling gap to the day range check above — validate against the
    // actual month length (leap-year-aware, using the now-finalized `year`) so a
    // calendar-invalid line (e.g. "Feb 30") from the untrusted printer LIST output is
    // rejected instead of silently accepted.
    //
    // For the inferred-year (HH:MM) branch, an invalid day here doesn't mean the line is
    // calendar-invalid — it can mean the nearer of the two candidate years isn't a leap year
    // (a Feb 29 entry, #165). The other candidate is sound only when it is `current_year - 1`,
    // behind the reference. When it is `current_year`, being the farther candidate means lying
    // more than half a year ahead, outside the window the rollover above keeps (#249).
    // `current_year + 1` never gets here with a Feb 29: from a clock in `current_year`, that
    // day is further ahead than `MAX_NEXT_YEAR_AHEAD_MINUTES`.
    if day > days_in_month(month, year) {
        let earlier = current_year - 1;
        if year_is_inferred && year == current_year && day <= days_in_month(month, earlier) {
            year = earlier;
        } else {
            if year_is_inferred {
                log::warn!("Dropping LIST entry with no calendar-valid rollover-candidate year");
            }
            return None;
        }
    }

    Some(FtpFile {
        name,
        is_dir,
        size,
        modified: at(year),
        year_is_inferred,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_civil_from_days_known_dates() {
        assert_eq!(civil_from_days(0), (1970, 1, 1));
        assert_eq!(civil_from_days(11_016), (2000, 2, 29));
        assert_eq!(civil_from_days(19_723), (2024, 1, 1));
        assert_eq!(civil_from_days(20_513), (2026, 3, 1));
        assert_eq!(civil_from_days(-1), (1969, 12, 31));
        for days in [-1, 0, 11_016, 19_723, 20_513] {
            let (y, m, d) = civil_from_days(days);
            assert_eq!(days_from_civil(y, m, d), days);
        }
    }

    #[test]
    fn test_advance_timestamp_carries_into_the_year() {
        let t = |year, month, day, hour, minute, second| FtpTimestamp {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        assert_eq!(
            advance_timestamp(t(2024, 12, 31, 23, 59, 30), 45),
            t(2025, 1, 1, 0, 0, 15)
        );
        assert_eq!(
            advance_timestamp(t(2024, 2, 28, 12, 0, 0), 86_400),
            t(2024, 2, 29, 12, 0, 0)
        );
        assert_eq!(
            advance_timestamp(t(2026, 2, 2, 8, 57, 30), 0),
            t(2026, 2, 2, 8, 57, 30)
        );
    }

    #[test]
    fn test_month_abbreviation_any_case() {
        assert_eq!(parse_month("Jan"), Some(1));
        assert_eq!(parse_month("dec"), Some(12));
        assert_eq!(parse_month("JUN"), Some(6));
        assert_eq!(parse_month("Juny"), None);
    }

    #[test]
    fn test_leading_dash_filename_survives_listing() {
        // Regression: the parser used to run the full `validate_ftp_path` over inbound names,
        // so a real file named `-timelapse.mp4` was dropped from every listing with no error
        // and no log. The leading-dash and `..` rules guard command *arguments*, not names;
        // only the control-character check belongs on this side.
        let payload = "-rw-r--r--    1 1000     1000      1632221 Jun 17 12:14 -timelapse.mp4\r\n";

        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 6,
                day: 17,
                hour: 15,
                minute: 0,
            },
        );

        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "-timelapse.mp4");
    }

    #[test]
    fn test_control_character_filename_still_dropped() {
        let payload =
            "-rw-r--r--    1 1000     1000      1632221 Jun 17 12:14 bad\u{7}name.mp4\r\n";

        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 6,
                day: 17,
                hour: 15,
                minute: 0,
            },
        );

        assert!(files.is_empty());
    }

    #[test]
    fn test_standard_unix_file_parsing() {
        let payload = "-rw-r--r--    1 1000     1000      1632221 Jun 17 12:14 video_2026-06-17.mp4\r\n\
                       drwxr-xr-x    2 1000     1000         4096 Jun 17  2025 cache\n";

        // Baseline: We evaluate these listings at Jun 17, 2026, 15:00
        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 6,
                day: 17,
                hour: 15,
                minute: 0,
            },
        );

        assert_eq!(files.len(), 2);

        // Verify standard data payload properties
        let file = &files[0];
        assert_eq!(file.name, "video_2026-06-17.mp4");
        assert!(!file.is_dir);
        assert_eq!(file.size, 1632221);
        assert_eq!(file.modified.year, 2026);
        assert_eq!(file.modified.month, 6);
        assert_eq!(file.modified.day, 17);
        assert_eq!(file.modified.hour, 12);
        assert_eq!(file.modified.minute, 14);
        assert!(
            file.year_is_inferred,
            "HH:MM-format entry must be flagged as inferred"
        );

        // Verify standard directory node properties
        let dir = &files[1];
        assert_eq!(dir.name, "cache");
        assert!(dir.is_dir);
        assert_eq!(dir.size, 4096);
        assert_eq!(dir.modified.year, 2025);
        assert_eq!(dir.modified.month, 6);
        assert_eq!(dir.modified.day, 17);
        assert_eq!(dir.modified.hour, 0);
        assert_eq!(dir.modified.minute, 0);
        assert!(
            !dir.year_is_inferred,
            "explicit-YYYY-format entry must not be flagged as inferred"
        );
    }

    #[test]
    fn test_multiple_internal_spaces_preserved_exactly() {
        // Internal multi-space runs in the filename must round-trip exactly —
        // confirmed on real P1S hardware that collapsing them (the old `.join(" ")`
        // behavior) desyncs the reported name from the printer's actual on-disk name,
        // silently breaking delete_file/download_file for that file.
        let payload =
            "-rwxrwxrwx   1 root     root           12 Jan  1  2030 weird_spacing   name.3mf";
        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 6,
                day: 17,
                hour: 12,
                minute: 0,
            },
        );

        assert_eq!(files.len(), 1);
        let f = &files[0];
        assert_eq!(f.name, "weird_spacing   name.3mf");
        assert_eq!(f.size, 12);

        // Regression (#319): leading and trailing spaces are part of the name, so they must
        // survive too — only the single column separator before the name is dropped.
        let now = CurrentDateTime {
            year: 2026,
            month: 6,
            day: 17,
            hour: 12,
            minute: 0,
        };
        let files = parse_unix_listing(
            "-rw-r--r--    1 1000     1000      1024 Jun 17 12:00  lead.3mf\r\n\
             -rw-r--r--    1 1000     1000      1024 Jun 17 12:00 trail.3mf  \r\n",
            now,
        );
        let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, vec![" lead.3mf", "trail.3mf  "]);
        assert_eq!(f.modified.year, 2030);
    }

    #[test]
    fn test_feb_29_entry_weeks_ahead_keeps_the_reference_year() {
        // Read on 2024-01-15, `Feb 29 10:00` is six weeks ahead in 2024 and over ten months
        // behind in 2023, so 2024 is the nearer candidate, and it is a leap year. An entry
        // ahead of the reference is inside the server's HH:MM window (#643), the same as
        // `Feb 28 10:00` would be.
        let files = parse_unix_listing(
            "-rwxrwxrwx   1 root     root           12 Feb 29 10:00 leapfile.3mf",
            CurrentDateTime::new(2024, 1, 15, 0, 0),
        );
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].modified.year, 2024);
    }

    #[test]
    fn test_feb_29_entry_with_no_leap_candidate_is_dropped() {
        // Neither 2023 nor 2022 has a Feb 29, so no candidate year is calendar-valid.
        let files = parse_unix_listing(
            "-rwxrwxrwx   1 root     root           12 Feb 29 10:00 leapfile.3mf",
            CurrentDateTime::new(2023, 1, 15, 0, 0),
        );
        assert!(files.is_empty(), "got {files:?}");
    }

    #[test]
    fn test_entries_ahead_of_a_lagging_printer_clock_keep_its_year() {
        // Observed on a P1S (#643): its clock read 2026-10-02 07:56 and it listed these three,
        // up to 42 h later than that, in the HH:MM form. They are its newest files.
        let payload = "-rw-r--r--    1 1000     1000      1024 Oct  2 08:39 a.3mf\n\
                       -rw-r--r--    1 1000     1000      1024 Oct  3 23:32 b.3mf\n\
                       -rw-r--r--    1 1000     1000      1024 Oct  4 02:13 c.3mf\n";
        let files = parse_unix_listing(payload, CurrentDateTime::new(2026, 10, 2, 7, 56));
        assert_eq!(files.len(), 3);
        for f in &files {
            assert_eq!(f.modified.year, 2026, "{}", f.name);
            assert!(f.year_is_inferred);
        }
    }

    #[test]
    fn test_rollover_window_edge_is_half_a_year_ahead() {
        // From 2026-01-01 00:00, Jul 2 12:00 is 182 d 12 h ahead in 2026 and exactly as far
        // behind in 2025. The tie keeps 2026; a minute later, 2025 is nearer.
        let now = CurrentDateTime::new(2026, 1, 1, 0, 0);
        let payload = "-rw-r--r--    1 1000     1000      1024 Jul  2 12:00 edge.3mf\n\
                       -rw-r--r--    1 1000     1000      1024 Jul  2 12:01 past.3mf\n";
        let files = parse_unix_listing(payload, now);
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].modified.year, 2026);
        assert_eq!(files[1].modified.year, 2025);
    }

    #[test]
    fn test_entries_dated_before_2000_are_listed() {
        let payload = "-rw-r--r--    1 1000     1000      1024 Jan  1  1980 old.3mf\n\
                       drwxr-xr-x    2 1000     1000      4096 Jan  1  1980 old\n\
                       -rw-r--r--    1 1000     1000      1024 Dec 31  1969 older.3mf\n";
        let files = parse_unix_listing(payload, CurrentDateTime::new(2026, 6, 17, 12, 0));
        let got: Vec<_> = files
            .iter()
            .map(|f| (f.name.as_str(), f.is_dir, f.modified.year))
            .collect();
        assert_eq!(got, vec![("old.3mf", false, 1980), ("old", true, 1980)]);
        assert_eq!(
            parse_mdtm_timestamp("19700101000000").map(|t| t.year),
            Some(1970)
        );
    }

    #[test]
    fn test_january_entry_ahead_of_a_december_clock_is_next_year() {
        let line = "-rw-r--r--    1 1000     1000      1024 Jan  1 01:00 a.3mf";
        let files = parse_unix_listing(line, CurrentDateTime::new(2026, 12, 31, 23, 0));
        assert_eq!(files[0].modified.year, 2027);
    }

    #[test]
    fn test_next_year_is_used_only_up_to_three_days_ahead() {
        // From 2026-12-30 00:00, Jan 2 00:00 is 3 days ahead in 2027, and a minute more is not.
        let payload = "-rw-r--r--    1 1000     1000      1024 Jan  2 00:00 edge.3mf\n\
                       -rw-r--r--    1 1000     1000      1024 Jan  2 00:01 past.3mf\n";
        let files = parse_unix_listing(payload, CurrentDateTime::new(2026, 12, 30, 0, 0));
        assert_eq!(files[0].modified.year, 2027);
        assert_eq!(files[1].modified.year, 2026);
        // A host clock 203 days ahead of the printer's (`reference/02_ftps.md`): the file is old,
        // not 162 days in the future.
        let line = "-rw-r--r--    1 1000     1000      1024 Feb  2 08:57 old.3mf";
        let files = parse_unix_listing(line, CurrentDateTime::new(2026, 8, 24, 20, 35));
        assert_eq!(files[0].modified.year, 2026);
        // The same lag read on Dec 24: last January's file is 17 days ahead in 2027.
        let line = "-rw-r--r--    1 1000     1000      1024 Jan 10 08:57 old.3mf";
        let files = parse_unix_listing(line, CurrentDateTime::new(2026, 12, 24, 0, 0));
        assert_eq!(files[0].modified.year, 2026);
    }

    #[test]
    fn test_feb_29_rollover_retry_still_recovers_a_past_dated_entry() {
        // The backward retry #165 added: read on 2025-03-10, `Feb 29 10:00` is nearer in 2025,
        // which isn't a leap year, so the day check fails. The other candidate, 2024, is a
        // leap year behind the reference, so the entry is recovered rather than dropped.
        let files = parse_unix_listing(
            "-rwxrwxrwx   1 root     root           12 Feb 29 10:00 leapfile.3mf",
            CurrentDateTime {
                year: 2025,
                month: 3,
                day: 10,
                hour: 0,
                minute: 0,
            },
        );
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].modified.year, 2024);
        assert!(files[0].year_is_inferred);
    }

    #[test]
    fn test_listing_skips_blank_and_malformed_lines() {
        for (label, payload, expected) in [
            ("empty", "", &[][..]),
            ("whitespace only", "   \n  \n\r\n", &[][..]),
            (
                "malformed lines skipped",
                "not a valid listing line\n\
                 -rw-r--r--    1 1000     1000      1024 Jun 17 12:00 valid.3mf\n\
                 truncated\n",
                &["valid.3mf"][..],
            ),
        ] {
            let files = parse_unix_listing(
                payload,
                CurrentDateTime {
                    year: 2026,
                    month: 6,
                    day: 17,
                    hour: 15,
                    minute: 0,
                },
            );
            let names: Vec<&str> = files.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(names, expected, "{label}");
        }
    }

    #[test]
    fn test_garbage_timestamp_rejected() {
        // Day/hour/minute weren't range-validated (unlike month), so a malformed
        // "Jun 99 88:70 file.gcode" entry would previously reach FtpFile verbatim.
        let payload = "-rw-r--r--    1 1000     1000      1024 Jun 99 12:00 bad_day.gcode\n\
                       -rw-r--r--    1 1000     1000      1024 Jun 17 88:00 bad_hour.gcode\n\
                       -rw-r--r--    1 1000     1000      1024 Jun 17 12:70 bad_minute.gcode\n\
                       -rw-r--r--    1 1000     1000      1024 Jun 17 12:00 valid.gcode\n";
        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 6,
                day: 17,
                hour: 15,
                minute: 0,
            },
        );
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].name, "valid.gcode");
    }

    #[test]
    fn test_temporal_rollover_boundary_heuristics() {
        // Today is January 2nd, 2026 (01:15).
        // We parse a file modified on December 31st containing a timestamp of 23:59.
        // It has no year representation, so standard logic yields December 31st, 2026.
        // That is almost a year ahead, so the entry is nearer in December 31st, 2025.
        let payload = "-rw-r--r--    1 1000     1000          100 Dec 31 23:59 print_job.gcode";
        let files = parse_unix_listing(
            payload,
            CurrentDateTime {
                year: 2026,
                month: 1,
                day: 2,
                hour: 1,
                minute: 15,
            },
        );

        assert_eq!(files.len(), 1);
        let file = &files[0];
        assert_eq!(file.modified.year, 2025);
        assert_eq!(file.modified.month, 12);
        assert_eq!(file.modified.day, 31);
        assert_eq!(file.modified.hour, 23);
        assert_eq!(file.modified.minute, 59);
    }

    #[test]
    fn test_parse_mdtm_timestamp_accepts() {
        let ts = |year, month, day, hour, minute, second| FtpTimestamp {
            year,
            month,
            day,
            hour,
            minute,
            second,
        };
        for (body, expected) in [
            // Canonical reply.
            ("20241103094107", ts(2024, 11, 3, 9, 41, 7)),
            // RFC 3659 permits a fractional-second suffix; vsFTPd doesn't emit one, but the reply
            // is the printer's to choose. Surrounding whitespace comes from the reply-line split.
            (" 20241103094107.250 ", ts(2024, 11, 3, 9, 41, 7)),
            // 2024 is a leap year, so Feb 29 is real.
            ("20240229120000", ts(2024, 2, 29, 12, 0, 0)),
            // Second 60 is representable in UTC.
            ("20241103094160", ts(2024, 11, 3, 9, 41, 60)),
        ] {
            let t =
                parse_mdtm_timestamp(body).unwrap_or_else(|| panic!("{body:?}: valid MDTM body"));
            assert_eq!(t, expected, "{body:?}");
        }
        // 2023 is not a leap year.
        assert!(parse_mdtm_timestamp("20230229120000").is_none());
    }

    #[test]
    fn test_parse_mdtm_timestamp_rejects_malformed_and_out_of_range() {
        // Wrong length, non-digits, and a plausible-looking but calendar-invalid date must all
        // be rejected rather than silently yielding a wrong timestamp; the reply is untrusted.
        assert!(parse_mdtm_timestamp("2024110309410").is_none());
        assert!(parse_mdtm_timestamp("202411030941070").is_none());
        assert!(parse_mdtm_timestamp("").is_none());
        assert!(parse_mdtm_timestamp("2024110309410x").is_none());
        assert!(parse_mdtm_timestamp("19691231235959").is_none()); // predates MIN_FILE_YEAR
        assert!(parse_mdtm_timestamp("20241303094107").is_none()); // month 13
        assert!(parse_mdtm_timestamp("20241100094107").is_none()); // day 0
        assert!(parse_mdtm_timestamp("20240230094107").is_none()); // Feb 30
        assert!(parse_mdtm_timestamp("20241103244107").is_none()); // hour 24
        assert!(parse_mdtm_timestamp("20241103096107").is_none()); // minute 61
        assert!(parse_mdtm_timestamp("20241103094161").is_none()); // second 61
    }
}
