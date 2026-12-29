//! OCaml native-code symbol demangling.
//!
//! `ocamlopt` prefixes `caml` to the compilation unit name, which starts with
//! an uppercase letter, and appends the value's name and a numeric stamp:
//!
//! | OCaml           | Separator | Escape  | Example                  |
//! | --------------- | --------- | ------- | ------------------------ |
//! | 4.x and 5.0     | `__`      | `$xx`   | `camlList__map_270`      |
//! | 5.1 onwards     | `.`       | `$xx`   | `camlStdlib__List.map_270` |
//! | MSVC (5.2+), macOS and MinGW (5.4+) | `$` | `$xx` (5.2, 5.3), `$$xx` (5.4+) | `camlList$map_270` |
//!
//! `__` also joins the parts of a wrapped library's unit name
//! (`Dune__exe__Main`), so it is rendered as `.` in every version, as
//! `tools/perf/util/demangle-ocaml.c` does. Characters outside
//! `[A-Za-z0-9_]`, such as operator names, are written as two lowercase hex
//! digits after the escape prefix.
//!
//! Where `$` is both the separator and the escape, `$xx` is read as an escape
//! only when it stands for ASCII punctuation or is part of a valid UTF-8
//! sequence. An identifier cannot start with a digit, so a separator is never
//! mistaken for an ASCII escape.
//!
//! The trailing `_<stamp>` of the value name is removed, so functions that
//! share a name in one module render the same. Runtime primitives such as
//! `caml_alloc` have an underscore after `caml` and are not mangled names.
//!
//! Sources:
//! <https://github.com/ocaml/ocaml/blob/5.4/middle_end/compilenv.ml>,
//! <https://github.com/ocaml/ocaml/blob/5.4/asmcomp/emitaux.ml>,
//! <https://github.com/ocaml/ocaml/blob/5.2/asmcomp/emitaux.ml>,
//! <https://github.com/ocaml/ocaml/blob/4.14/middle_end/compilenv.ml>,
//! <https://github.com/torvalds/linux/blob/master/tools/perf/util/demangle-ocaml.c>.
//!
//! # Auto-detection
//!
//! OCaml is **explicit-request-only**: `camlFoo__bar` is an ordinary C
//! identifier. Use [`crate::demangle_as`] when the symbol is known to come
//! from OCaml.
//!
//! # Examples
//!
//! ```
//! # #[cfg(feature = "ocaml")] {
//! use multi_demangle::{demangle_as, DemangleOptions};
//!
//! assert_eq!(
//!     demangle_as("ocaml", "camlStdlib__bytes__$2b$2b_2205", DemangleOptions::complete()),
//!     Some("Stdlib.bytes.++".to_string())
//! );
//! # }
//! ```

// Without the feature nothing calls into this module.
#![cfg_attr(not(feature = "ocaml"), allow(dead_code))]

use crate::DemangleOptions;

/// Longest symbol that is examined; longer input is rejected.
const MAX_SYMBOL_LEN: usize = 16 * 1024;

/// Reads two lowercase hex digits at the start of `s`.
fn hex_byte(s: &[u8]) -> Option<u8> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    };
    match s {
        [hi, lo, ..] => Some(digit(*hi)? * 16 + digit(*lo)?),
        _ => None,
    }
}

/// Reads the run of `$xx` escapes at the start of `s` that forms one
/// character: a single ASCII punctuation byte or a UTF-8 sequence. Returns the
/// character and the number of bytes consumed.
fn single_dollar_escape(s: &[u8]) -> Option<(char, usize)> {
    let byte_at = |index: usize| match s.get(index * 3..) {
        Some([b'$', rest @ ..]) => hex_byte(rest),
        _ => None,
    };
    let first = byte_at(0)?;
    let len = match first {
        0x00..=0x7f => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return None,
    };
    let mut buf = [0u8; 4];
    for (index, slot) in buf.iter_mut().take(len).enumerate() {
        *slot = byte_at(index)?;
    }
    let c = std::str::from_utf8(&buf[..len]).ok()?.chars().next()?;
    let ambiguous = c.is_ascii_alphanumeric() || c == '_';
    (!ambiguous && !c.is_control()).then_some((c, len * 3))
}

/// Splits the symbol after `caml` into decoded path components.
fn components(path: &str) -> Option<Vec<String>> {
    let bytes = path.as_bytes();
    // `$$` marks the macOS and MinGW scheme of OCaml 5.4, where every escape
    // is written with it and a lone `$` is always a separator. There a
    // separator precedes every escape, so the first `$` run is never exactly
    // two long. That shape is the `$` separator followed by a `$xx` escape.
    let double_escapes = path.find('$').is_some_and(|first| {
        let run = &path[first..];
        path.contains("$$") && (!run.starts_with("$$") || run.starts_with("$$$"))
    });

    let mut parts = Vec::new();
    let mut current: Vec<u8> = Vec::new();
    // Escaped bytes are only checked for UTF-8 once their component is whole.
    let finish = |current: &mut Vec<u8>, parts: &mut Vec<String>| -> Option<()> {
        let part = String::from_utf8(std::mem::take(current)).ok()?;
        if part.is_empty() || part.chars().any(char::is_control) {
            return None;
        }
        parts.push(part);
        Some(())
    };

    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        if double_escapes && rest.starts_with(b"$$") {
            if let Some(byte) = hex_byte(&rest[2..]) {
                current.push(byte);
                i += 4;
                continue;
            }
        }
        match rest[0] {
            b'$' => {
                let escape = if double_escapes {
                    None
                } else {
                    single_dollar_escape(rest)
                };
                match escape {
                    Some((c, used)) => {
                        current.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                        i += used;
                        continue;
                    }
                    None => finish(&mut current, &mut parts)?,
                }
            }
            b'.' => finish(&mut current, &mut parts)?,
            b'_' if rest.starts_with(b"__")
                && !current.is_empty()
                && rest.get(2).is_some_and(|&b| b != b'_') =>
            {
                finish(&mut current, &mut parts)?;
                i += 1;
            }
            b if b.is_ascii_alphanumeric() || b == b'_' => current.push(b),
            _ => return None,
        }
        i += 1;
    }
    finish(&mut current, &mut parts)?;
    Some(parts)
}

/// Demangles an OCaml symbol into `Module.Sub.name`. The mangling carries no
/// types, so the options have no effect.
pub(crate) fn demangle(symbol: &str, _opts: DemangleOptions) -> Option<String> {
    if symbol.len() > MAX_SYMBOL_LEN {
        return None;
    }
    // Mach-O adds an underscore.
    let symbol = symbol.strip_prefix('_').unwrap_or(symbol);
    let path = symbol.strip_prefix("caml")?;
    if !path.starts_with(|c: char| c.is_ascii_uppercase()) {
        return None;
    }
    let mut parts = components(path)?;
    if parts.len() > 1 {
        let last = parts.last_mut()?;
        if let Some((name, stamp)) = last.rsplit_once('_') {
            if !name.is_empty() && !stamp.is_empty() && stamp.bytes().all(|b| b.is_ascii_digit()) {
                last.truncate(name.len());
            }
        }
    }
    Some(parts.join("."))
}
