*[bambino](../../index.md) / [diagnostics](../index.md) / [hms](index.md)*

---

# Module `hms`

# HMS Diagnostic Telemetry Parsing & Unpacking Engine

Provides mathematical decoders to unpack physical printer hardware fault codes,
warning levels, and operational alerts from telemetry status streams [REF-DIAG-HMS].

This module parses:
1. The 32-bit `print_error` register into short-code formats.
2. The `hms` array containing active telemetry blocks (`attr` and `code`) into
   both 16-character Wiki slugs and 8-character local short-codes.

## Technical Specifications
* **Fault Isolation**: Filters out non-error statuses, cataloged `hms[]` progress
  messages, and user action confirmation
  echoes (such as user-initiated cancellation events) to isolate genuine hardware
  failures from routine system state updates. The threshold differs per path: the
  low 16-bit word (< `0x4000`) gates the `print_error` register, while `hms[]`
  entries compare the full 32-bit `code` — a low-word-only check there would
  misclassify nearly every real fault.

## Contents

- [Types](#types)
  - [`DecodedHmsAlert`](#decodedhmsalert)
  - [`DecodedPrintError`](#decodedprinterror)
  - [`HmsSeverity`](#hmsseverity)
  - [`HmsWikiLanguage`](#hmswikilanguage)
- [Functions](#functions)
  - [`decode_hms_alert`](#decode-hms-alert)
  - [`decode_print_error`](#decode-print-error)
- [Constants](#constants)
  - [`HMS_WIKI_HOME_URL`](#hms-wiki-home-url)

## Quick Reference

| Item | Kind | Description |
|------|------|-------------|
| [`DecodedHmsAlert`](#decodedhmsalert) | struct | Fully decoded representation of an active diagnostic entry from the `hms` telemetry array. |
| [`DecodedPrintError`](#decodedprinterror) | struct | Fully decoded representation of the primary system `print_error` register. |
| [`HmsSeverity`](#hmsseverity) | enum | Numerical classification of the severity level of an HMS diagnostic alert. |
| [`HmsWikiLanguage`](#hmswikilanguage) | enum | Language of the wiki page [`DecodedHmsAlert::wiki_url`](#decodedhmsalert) links to. |
| [`decode_hms_alert`](#decode-hms-alert) | fn | Decodes an active entry from the `hms` telemetry array [REF-DIAG-HMS]. |
| [`decode_print_error`](#decode-print-error) | fn | Normalizes the 32-bit decimal `print_error` register into its active diagnostic short-code. |
| [`HMS_WIKI_HOME_URL`](#hms-wiki-home-url) | const | Bambu Lab's HMS index page, the fallback when a code has no page of its own. |

## Types

### `DecodedHmsAlert`

```rust
struct DecodedHmsAlert {
    pub model: crate::models::PrinterModel,
    pub wiki_key: String,
    pub short_code: String,
    pub severity: HmsSeverity,
    pub module_id: u8,
    pub is_genuine_fault: bool,
}
```

Fully decoded representation of an active diagnostic entry from the `hms` telemetry array.

#### Fields

- **`model`**: `crate::models::PrinterModel`

  The printer model that reported the alert, which selects its [`wiki_url`](#decodedhmsalert) page.

- **`wiki_key`**: `String`

  The standard 16-character wiki troubleshooting key (`MMMM_MMMM_CCCC_CCCC`).

- **`short_code`**: `String`

  The local 8-character short-code format displayed on the physical LCD panel (`MMMM_CCCC`).

- **`severity`**: `HmsSeverity`

  Decoded physical severity rating of the active system alert.

- **`module_id`**: `u8`

  Unique identifier of the source hardware module executing under failure.

- **`is_genuine_fault`**: `bool`

  Flags whether this alert represents a genuine hardware fault rather than a progress or state step.

#### Implementations

- <span id="decodedhmsalert-wiki-url"></span>`fn wiki_url(&self, language: HmsWikiLanguage) -> String` — [`HmsWikiLanguage`](#hmswikilanguage)

  Builds a link to this alert's troubleshooting page on Bambu Lab's wiki.

  The link goes through Bambu Lab's redirector, as BambuStudio's does, because the page's
  real path contains a model family that can't be derived from the code [REF-DIAG-HMS-WIKI].
  This only formats the URL; it makes no request.

  The alert's `model` selects the page written for that printer. [`PrinterModel::Unknown`](../../models/index.md#printermodel)
  leaves the choice to the redirector. Only the model's serial prefix goes into the URL,
  never a full serial number.

  A code with no page for the model redirects to [`HMS_WIKI_HOME_URL`](#hms-wiki-home-url).

  ```rust
  use bambino::diagnostics::{HmsWikiLanguage, decode_hms_alert};
  use bambino::models::PrinterModel;

  let alert = decode_hms_alert(PrinterModel::H2D, 0x0300_0100, 0x0001_0007);
  assert_eq!(
      alert.wiki_url(HmsWikiLanguage::English),
      "https://e.bambulab.com/index.php?e=0300010000010007&d=094&s=device_hms&lang=en",
  );
  ```

#### Trait Implementations

##### `impl Clone for DecodedHmsAlert`

- <span id="decodedhmsalert-clone"></span>`fn clone(&self) -> DecodedHmsAlert` — [`DecodedHmsAlert`](#decodedhmsalert)

##### `impl Debug for DecodedHmsAlert`

- <span id="decodedhmsalert-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DecodedHmsAlert`

##### `impl Hash for DecodedHmsAlert`

- <span id="decodedhmsalert-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DecodedHmsAlert`

- <span id="decodedhmsalert-partialeq-eq"></span>`fn eq(&self, other: &DecodedHmsAlert) -> bool` — [`DecodedHmsAlert`](#decodedhmsalert)

### `DecodedPrintError`

```rust
struct DecodedPrintError {
    pub code: u32,
    pub short_code: String,
    pub module_id: u8,
    pub is_genuine_fault: bool,
}
```

Fully decoded representation of the primary system `print_error` register.

Unlike `hms[]` alerts, these codes don't map to wiki pages; use [`HMS_WIKI_HOME_URL`](#hms-wiki-home-url) where
a link is needed.

#### Fields

- **`code`**: `u32`

  The raw `print_error` register value this was decoded from — what the error-dialog
  commands (`PrinterClient::ignore_error_and_resume` and friends) take.

- **`short_code`**: `String`

  The local 8-character short-code format displayed on the physical LCD panel (`MMMM_CCCC`).

- **`module_id`**: `u8`

  Unpacked system module code where the primary print execution halted.

- **`is_genuine_fault`**: `bool`

  Flags whether this error register holds a genuine hardware failure block.

#### Trait Implementations

##### `impl Clone for DecodedPrintError`

- <span id="decodedprinterror-clone"></span>`fn clone(&self) -> DecodedPrintError` — [`DecodedPrintError`](#decodedprinterror)

##### `impl Debug for DecodedPrintError`

- <span id="decodedprinterror-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for DecodedPrintError`

##### `impl Hash for DecodedPrintError`

- <span id="decodedprinterror-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for DecodedPrintError`

- <span id="decodedprinterror-partialeq-eq"></span>`fn eq(&self, other: &DecodedPrintError) -> bool` — [`DecodedPrintError`](#decodedprinterror)

### `HmsSeverity`

```rust
enum HmsSeverity {
    Fatal,
    Serious,
    Warning,
    Info,
    Unknown,
}
```

Numerical classification of the severity level of an HMS diagnostic alert.

#### Variants

- **`Fatal`**

  Severe operational failure requiring immediate print execution halt.

- **`Serious`**

  High-priority alert requiring user intervention before execution resumes.

- **`Warning`**

  Non-blocking warning indicating minor runtime or environment issues.

- **`Info`**

  Routine information prompt or system state confirmation event.

- **`Unknown`**

  Fallback classification for unrecognized alert bounds.

#### Implementations

- <span id="hmsseverity-from-code"></span>`fn from_code(code: u32) -> Self`

  Extracts the severity level from the high 16 bits of the 32-bit `code` value.

  Bit representation: `(code >> 16) & 0xFFFF` [REF-DIAG-HMS]. Confirmed against
  BambuStudio's `parse_hms_info` (`DevHMS.cpp`, identical in OrcaSlicer) and
  pybambu's `get_HMS_severity`, both of which derive severity from `code >> 16`.

#### Trait Implementations

##### `impl Clone for HmsSeverity`

- <span id="hmsseverity-clone"></span>`fn clone(&self) -> HmsSeverity` — [`HmsSeverity`](#hmsseverity)

##### `impl Copy for HmsSeverity`

##### `impl Debug for HmsSeverity`

- <span id="hmsseverity-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Eq for HmsSeverity`

##### `impl Hash for HmsSeverity`

- <span id="hmsseverity-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HmsSeverity`

- <span id="hmsseverity-partialeq-eq"></span>`fn eq(&self, other: &HmsSeverity) -> bool` — [`HmsSeverity`](#hmsseverity)

### `HmsWikiLanguage`

```rust
enum HmsWikiLanguage {
    English,
    Chinese,
}
```

Language of the wiki page [`DecodedHmsAlert::wiki_url`](#decodedhmsalert) links to.

Bambu Lab's redirector was seen to serve only these two; it answered other language codes
with the English page.

#### Variants

- **`English`**

  English.

- **`Chinese`**

  Simplified Chinese.

#### Trait Implementations

##### `impl Clone for HmsWikiLanguage`

- <span id="hmswikilanguage-clone"></span>`fn clone(&self) -> HmsWikiLanguage` — [`HmsWikiLanguage`](#hmswikilanguage)

##### `impl Copy for HmsWikiLanguage`

##### `impl Debug for HmsWikiLanguage`

- <span id="hmswikilanguage-debug-fmt"></span>`fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result`

##### `impl Default for HmsWikiLanguage`

- <span id="hmswikilanguage-default"></span>`fn default() -> HmsWikiLanguage` — [`HmsWikiLanguage`](#hmswikilanguage)

##### `impl Eq for HmsWikiLanguage`

##### `impl Hash for HmsWikiLanguage`

- <span id="hmswikilanguage-hash"></span>`fn hash<__H: hash::Hasher>(&self, state: &mut __H)`

##### `impl PartialEq for HmsWikiLanguage`

- <span id="hmswikilanguage-partialeq-eq"></span>`fn eq(&self, other: &HmsWikiLanguage) -> bool` — [`HmsWikiLanguage`](#hmswikilanguage)


---

## Functions

### `decode_hms_alert`

```rust
fn decode_hms_alert(model: crate::models::PrinterModel, attr: u32, code: u32) -> DecodedHmsAlert
```

**Types:** [`PrinterModel`](../../models/index.md#printermodel), [`DecodedHmsAlert`](#decodedhmsalert)

Decodes an active entry from the `hms` telemetry array [REF-DIAG-HMS].

Unpacks the 32-bit `attr` and `code` parameters to reconstruct standard Wiki-slug
tracking variables, extract severity ratings, isolate module indexes, and filter
transient state updates.

`model` is only recorded on the alert, for [`DecodedHmsAlert::wiki_url`](#decodedhmsalert); it doesn't affect
the decoding. Pass [`PrinterModel::Unknown`](../../models/index.md#printermodel) when it isn't known. For a connected printer,
`Telemetry::active_hms_alerts` supplies it.

### `decode_print_error`

```rust
fn decode_print_error(print_error: u32) -> Option<DecodedPrintError>
```

**Types:** [`DecodedPrintError`](#decodedprinterror)

Normalizes the 32-bit decimal `print_error` register into its active diagnostic short-code.

Under the over-the-wire telemetry channel, the `print_error` status is passed as a packed
decimal integer. Reconstructing this to LCD standards requires hex-string conversion
and formatting with an underscore separator [REF-DIAG-HMS].


---

## Constants

### `HMS_WIKI_HOME_URL`
```rust
const HMS_WIKI_HOME_URL: &str;
```

Bambu Lab's HMS index page, the fallback when a code has no page of its own.

Also the only wiki link to offer for a [`DecodedPrintError`](#decodedprinterror): no `print_error` code tested
had a page [REF-DIAG-HMS-WIKI].

