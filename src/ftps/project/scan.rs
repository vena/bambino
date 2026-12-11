//! # Taking a few top-level keys out of a JSON member as it inflates
//!
//! `Metadata/project_settings.config` is about 64 KB of JSON, and a read wants half a dozen of
//! its keys; `Metadata/plate_<N>.json` is small but carries a bounding box per object. Neither is
//! kept: [`KeyScan`] takes the bytes as they come out of the inflater, a byte at a time so chunk
//! and window boundaries don't matter, and records the value of each wanted key of the top-level
//! object. A value is a string, a bare scalar (a number or `true`), or an array of those; every
//! key not asked for is passed over without being kept, and a wanted key whose value is an
//! object, or an array holding an array or object, is unknown.
//!
//! **Bounds.** A scalar or array element longer than [`SCAN_VALUE_MAX`] bytes, an array of more
//! than [`SCAN_LIST_MAX`] elements, or a string holding an escape makes that key's value unknown
//! (`None`), never cut short. Only the first occurrence of a key counts.

#[cfg(not(feature = "std"))]
use alloc::{string::String, vec::Vec};

/// The longest scalar or array element kept; the longest wanted value is a preset name, under 64 bytes.
pub(crate) const SCAN_VALUE_MAX: usize = 128;
/// The most elements an array value may have; BambuStudio projects hold up to 32 filaments.
pub(crate) const SCAN_LIST_MAX: usize = 64;

/// A wanted key's value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Scanned {
    /// A string's text, or a bare scalar as written.
    Scalar(String),
    /// An array's elements, each a string's text or a bare scalar as written.
    List(Vec<String>),
}

/// What the scanner expects next in the top-level object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Expect {
    /// A key, or the object's end.
    Key,
    /// The `:` after a key.
    Colon,
    /// A key's value.
    Value,
    /// A `,` or the object's end, after a value.
    Comma,
}

/// What the string or bare scalar being read is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Nothing wanted: pass over it.
    Skip,
    /// A key of the top-level object.
    Key,
    /// The value of wanted key `k`.
    Value(usize),
    /// An element of wanted key `k`'s array.
    Element(usize),
}

/// Where the lexer is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lex {
    /// Between tokens.
    Between,
    /// Inside a string; `true` right after a backslash.
    String(bool),
    /// Inside a bare scalar.
    Bare,
}

/// Records the first value of each of `keys` in the top-level JSON object fed to it.
#[derive(Debug, Clone)]
pub(crate) struct KeyScan {
    keys: &'static [&'static str],
    found: Vec<Option<Scanned>>,
    /// Keys already seen once: a later occurrence is passed over.
    seen: Vec<bool>,
    lex: Lex,
    role: Role,
    depth: u32,
    expect: Expect,
    /// The wanted key whose value comes next, when the last key read was wanted.
    pending: Option<usize>,
    /// The wanted key whose array is open at depth 2, its elements so far, and whether one failed.
    list: Option<(usize, Vec<String>, bool)>,
    token: Vec<u8>,
    token_ok: bool,
}

impl KeyScan {
    /// A scan for `keys` that has seen nothing.
    pub(crate) fn new(keys: &'static [&'static str]) -> Self {
        Self {
            keys,
            found: keys.iter().map(|_| None).collect(),
            seen: keys.iter().map(|_| false).collect(),
            lex: Lex::Between,
            role: Role::Skip,
            depth: 0,
            expect: Expect::Key,
            pending: None,
            list: None,
            token: Vec::new(),
            token_ok: true,
        }
    }

    /// The value of `keys[index]`, or `None` when it wasn't seen or broke a bound.
    pub(crate) fn value(&self, index: usize) -> Option<&Scanned> {
        self.found.get(index)?.as_ref()
    }

    /// The text of `keys[index]` when its value is a scalar.
    pub(crate) fn scalar(&self, index: usize) -> Option<&str> {
        match self.value(index)? {
            Scanned::Scalar(text) => Some(text),
            Scanned::List(_) => None,
        }
    }

    /// The elements of `keys[index]` when its value is an array.
    pub(crate) fn list(&self, index: usize) -> Option<&[String]> {
        match self.value(index)? {
            Scanned::List(items) => Some(items),
            Scanned::Scalar(_) => None,
        }
    }

    /// Takes the next bytes of the member.
    pub(crate) fn feed(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.step(byte);
        }
    }

    fn step(&mut self, byte: u8) {
        match self.lex {
            Lex::String(true) => self.lex = Lex::String(false),
            Lex::String(false) => match byte {
                b'\\' => {
                    self.lex = Lex::String(true);
                    // An escape is never decoded: a wanted value holding one is unknown.
                    self.token_ok = false;
                }
                b'"' => {
                    self.lex = Lex::Between;
                    self.token_done();
                }
                _ => self.push(byte),
            },
            Lex::Bare => {
                if matches!(byte, b',' | b']' | b'}' | b':') || byte.is_ascii_whitespace() {
                    self.lex = Lex::Between;
                    self.token_done();
                    self.structural(byte);
                } else {
                    self.push(byte);
                }
            }
            Lex::Between => self.structural(byte),
        }
    }

    /// Handles a byte between tokens.
    fn structural(&mut self, byte: u8) {
        match byte {
            b'"' => {
                self.begin_token();
                self.lex = Lex::String(false);
            }
            b'{' | b'[' => {
                // An element that is itself an array or object isn't kept, so the list would
                // come out short: it is unknown instead.
                if self.depth == 2 {
                    if let Some((_, _, ok)) = self.list.as_mut() {
                        *ok = false;
                    }
                }
                if self.depth == 1 && self.expect == Expect::Value {
                    if let (b'[', Some(k)) = (byte, self.pending) {
                        self.list = Some((k, Vec::new(), true));
                    }
                    self.pending = None;
                    self.expect = Expect::Comma;
                }
                if self.depth == 0 {
                    self.expect = Expect::Key;
                }
                self.depth = self.depth.saturating_add(1);
            }
            b'}' | b']' => {
                if self.depth == 2 && byte == b']' {
                    if let Some((k, items, ok)) = self.list.take() {
                        if ok && self.found[k].is_none() {
                            self.found[k] = Some(Scanned::List(items));
                        }
                    }
                }
                self.depth = self.depth.saturating_sub(1);
            }
            b':' if self.depth == 1 && self.expect == Expect::Colon => self.expect = Expect::Value,
            b',' if self.depth == 1 => self.expect = Expect::Key,
            _ if byte.is_ascii_whitespace() || matches!(byte, b':' | b',') => {}
            _ => {
                self.begin_token();
                self.lex = Lex::Bare;
                self.push(byte);
            }
        }
    }

    /// Decides what the token starting now is for.
    fn begin_token(&mut self) {
        self.token.clear();
        self.token_ok = true;
        self.role = match (self.depth, self.expect) {
            (1, Expect::Key) => Role::Key,
            (1, Expect::Value) => self.pending.map_or(Role::Skip, Role::Value),
            (2, _) => self
                .list
                .as_ref()
                .map_or(Role::Skip, |(k, ..)| Role::Element(*k)),
            _ => Role::Skip,
        };
    }

    fn push(&mut self, byte: u8) {
        if self.role == Role::Skip || !self.token_ok {
            return;
        }
        if self.token.len() == SCAN_VALUE_MAX {
            self.token_ok = false;
        } else {
            self.token.push(byte);
        }
    }

    /// A string or bare scalar has ended.
    fn token_done(&mut self) {
        let text = core::str::from_utf8(&self.token)
            .ok()
            .filter(|_| self.token_ok)
            .map(String::from);
        match self.role {
            Role::Key => {
                self.pending = text.and_then(|key| {
                    let k = self.keys.iter().position(|wanted| *wanted == key)?;
                    (!core::mem::replace(&mut self.seen[k], true)).then_some(k)
                });
                self.expect = Expect::Colon;
            }
            Role::Value(k) => {
                if let Some(text) = text {
                    self.found[k] = Some(Scanned::Scalar(text));
                }
                self.pending = None;
                self.expect = Expect::Comma;
            }
            Role::Element(_) => {
                if let Some((_, items, ok)) = self.list.as_mut() {
                    match text {
                        Some(text) if *ok && items.len() < SCAN_LIST_MAX => items.push(text),
                        _ => *ok = false,
                    }
                }
            }
            Role::Skip => {
                if self.depth == 1 && self.expect == Expect::Value {
                    self.pending = None;
                    self.expect = Expect::Comma;
                }
            }
        }
        self.role = Role::Skip;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(not(feature = "std"))]
    use alloc::{string::ToString, vec};

    const KEYS: &[&str] = &[
        "printer_model",
        "filament_type",
        "filament_ids",
        "nozzle_diameter",
    ];

    fn scan(text: &str, chunk: usize) -> KeyScan {
        let mut scan = KeyScan::new(KEYS);
        for piece in text.as_bytes().chunks(chunk) {
            scan.feed(piece);
        }
        scan
    }

    fn list(items: &[&str]) -> Option<Scanned> {
        Some(Scanned::List(items.iter().map(|s| s.to_string()).collect()))
    }

    #[test]
    fn test_scan_takes_strings_arrays_and_numbers_at_any_chunking() {
        let text = "{\n\t\"bbox_objects\": [{\"name\": \"printer_model\", \"id\": 1}],\n\t\
                    \"machine_start_gcode\": \"M17 \\\"printer_model\\\": \\\"X\\\"\",\n\t\
                    \"printer_model\": \"Bambu Lab P1S\",\n\t\
                    \"filament_type\": [\n\t\t\"PLA\",\n\t\t\"PETG\"\n\t],\n\t\
                    \"filament_ids\":[0,3],\"nozzle_diameter\":0.4000000059604645,\n\t\
                    \"printer_model\": \"Bambu Lab X1\"\n}";
        for chunk in [1, 2, 3, 7, 64, text.len()] {
            let s = scan(text, chunk);
            assert_eq!(s.scalar(0), Some("Bambu Lab P1S"), "chunk {chunk}");
            assert_eq!(s.value(1).cloned(), list(&["PLA", "PETG"]), "chunk {chunk}");
            assert_eq!(s.value(2).cloned(), list(&["0", "3"]), "chunk {chunk}");
            assert_eq!(s.scalar(3), Some("0.4000000059604645"), "chunk {chunk}");
        }
    }

    #[test]
    fn test_scan_leaves_a_value_it_cannot_keep_unknown() {
        let long = "x".repeat(SCAN_VALUE_MAX + 1);
        let many = vec!["\"a\""; SCAN_LIST_MAX + 1].join(",");
        let text = format!(
            "{{\"printer_model\": \"{long}\", \"filament_type\": [{many}], \
             \"filament_ids\": [\"a\\\"b\"], \"nozzle_diameter\": {{\"x\": 1}}}}"
        );
        let s = scan(&text, 5);
        for (k, key) in KEYS.iter().enumerate() {
            assert_eq!(s.value(k), None, "key {key}");
        }
        // A nested element would shift every later index: the list is unknown, not short.
        let text = "{\"filament_type\": [\"PLA\", [\"PETG\"], \"ABS\"], \"filament_ids\": [{\"a\": 1}, 2], \"printer_model\": \"P\"}";
        for chunk in [1, 3, text.len()] {
            let s = scan(text, chunk);
            assert_eq!(s.value(1), None, "chunk {chunk}");
            assert_eq!(s.value(2), None, "chunk {chunk}");
            assert_eq!(s.scalar(0), Some("P"), "chunk {chunk}");
        }
    }

    #[test]
    fn test_scan_of_nothing_wanted_finds_nothing() {
        let s = scan(
            "{\"a\": [1, {\"printer_model\": \"P\"}], \"b\": \"printer_model\"}",
            4,
        );
        assert_eq!(s.value(0), None);
        assert_eq!(scan("", 1).value(0), None);
    }
}
