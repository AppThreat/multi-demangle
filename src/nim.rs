//! Nim symbol demangling (C and C++ backends).
//!
//! The C backend names a Nim symbol after its identifier, encoded by `mangle`
//! in `compiler/mangleutils.nim` (`compiler/ccgutils.nim` before 2.0), plus a
//! suffix that depends on the compiler version:
//!
//! | Nim                  | Symbol                            | Rendered      |
//! | -------------------- | --------------------------------- | ------------- |
//! | 1.0 to 1.4           | `<name>__<hash>[_<n>][<module>]`  | `name`        |
//! | 1.6.2 to 1.6.18, 1.9 | `<name>__<module>_<n>`            | `module.name` |
//! | 1.6.20, 2.0, 2.2     | `<name>__<module>_u<n>`           | `module.name` |
//! | development (`devel`) | `<name>_u<n>__<module>`          | `module.name` |
//!
//! `devel` also writes `_c<n>` for symbols minted by incremental compilation.
//! The hash form carries no module (the module glued after an inline
//! procedure's hash is the one that used it, not the one that defines it), so
//! only the name is rendered. The Nim 1.6.0 form `<name>_<module>_<n>` is not
//! accepted, because any C name ending in two underscore-separated words and a
//! number matches it.
//!
//! In `mangle`, operator characters become words (`=` is `eq`, `+` is `plus`)
//! and other bytes become `X` followed by two uppercase hex digits, and a
//! name that used either ends in `_`. The words have no delimiters, so they are
//! decoded only where the result is unambiguous: a name made of nothing but
//! words and escapes (an operator such as `[]=`), a lifetime hook
//! (`=destroy`), and a setter (`data=`). Any other name ending in `_` is
//! rejected unless it contains `X` escapes, which alone are decoded.
//!
//! Module names are encoded by `uniqueModuleName`
//! (`compiler/modulegraphs.nim`): `/` is `Z` and `.` is `O`, and both are
//! decoded. Other characters are written as their decimal code (`_` is `95`),
//! which cannot be told apart from digits in the path, so digits are left as
//! they are. `mangle` also drops an underscore that precedes a digit, so
//! `foo_1` and `foo1` cannot be told apart.
//!
//! Sources:
//! <https://github.com/nim-lang/Nim/blob/devel/compiler/mangleutils.nim>,
//! <https://github.com/nim-lang/Nim/blob/version-2-2/compiler/modulegraphs.nim>,
//! <https://github.com/nim-lang/Nim/blob/v1.6.18/compiler/ccgtypes.nim>,
//! <https://github.com/nim-lang/Nim/blob/v1.4.8/compiler/ccgtypes.nim>,
//! <https://github.com/nim-lang/Nim/blob/version-1-4/compiler/sighashes.nim>.
//!
//! # Auto-detection
//!
//! Nim is **explicit-request-only**: `name__module_u1` is an ordinary C
//! identifier. Use [`crate::demangle_as`] when the symbol is known to come
//! from Nim.
//!
//! # Examples
//!
//! ```
//! # #[cfg(feature = "nim")] {
//! use multi_demangle::{demangle_as, DemangleOptions};
//!
//! assert_eq!(
//!     demangle_as("nim", "toHex__pureZstrutils_u2107", DemangleOptions::complete()),
//!     Some("pure/strutils.toHex".to_string())
//! );
//! # }
//! ```

// Without the feature nothing calls into this module.
#![cfg_attr(not(feature = "nim"), allow(dead_code))]

use crate::DemangleOptions;

/// Longest symbol that is examined; longer input is rejected.
const MAX_SYMBOL_LEN: usize = 16 * 1024;

/// Shortest base64 MD5 signature hash: 16 bytes make 22 characters, more when
/// the digits 61 to 63 (written as two characters each) occur.
const MIN_HASH_LEN: usize = 22;

/// The words `mangle` writes for operator characters.
const WORDS: &[(&str, char)] = &[
    ("dollar", '$'),
    ("percent", '%'),
    ("amp", '&'),
    ("roof", '^'),
    ("emark", '!'),
    ("qmark", '?'),
    ("star", '*'),
    ("plus", '+'),
    ("minus", '-'),
    ("slash", '/'),
    ("backslash", '\\'),
    ("eq", '='),
    ("lt", '<'),
    ("gt", '>'),
    ("tilde", '~'),
    ("colon", ':'),
    ("dot", '.'),
    ("at", '@'),
    ("bar", '|'),
];

/// The lifetime hooks a Nim type can define, all spelled `=name`.
const HOOKS: &[&str] = &[
    "destroy", "copy", "sink", "trace", "dup", "wasMoved", "deepCopy",
];

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// Whether `s` can be a module name written by `uniqueModuleName`, which emits
/// only lowercase letters, digits, `Z` and `O`.
fn is_module(s: &str) -> bool {
    !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'Z' || b == b'O')
}

/// Strips a trailing `_u<n>` or `_c<n>` disambiguator.
fn strip_disambiguator(s: &str) -> Option<&str> {
    let (head, tail) = s.rsplit_once('_')?;
    let digits = tail.strip_prefix('u').or_else(|| tail.strip_prefix('c'))?;
    is_digits(digits).then_some(head)
}

/// Whether `tail` is a signature hash, optionally followed by a collision
/// counter and the module of an inline procedure.
fn is_hash_tail(tail: &str) -> bool {
    let (hash, rest) = match tail.split_once('_') {
        Some((hash, rest)) => (hash, Some(rest)),
        None => (tail, None),
    };
    hash.len() >= MIN_HASH_LEN
        && hash.bytes().all(|b| b.is_ascii_alphanumeric())
        && rest.is_none_or(|rest| {
            rest.starts_with(|c: char| c.is_ascii_digit())
                && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        })
}

/// Splits a symbol into the mangled name and the mangled module, if any.
fn split(symbol: &str) -> Option<(&str, Option<&str>)> {
    let (head, tail) = symbol.rsplit_once("__")?;

    // `<name>__<module>_u<n>`
    if let Some(module) = strip_disambiguator(tail) {
        return is_module(module).then_some((head, Some(module)));
    }
    // `<name>_u<n>__<module>`
    if let Some(name) = strip_disambiguator(head) {
        if is_module(tail) {
            return Some((name, Some(tail)));
        }
    }
    // `<name>__<module>_<n>`
    if let Some((module, number)) = tail.split_once('_') {
        if is_module(module) && is_digits(number) {
            return Some((head, Some(module)));
        }
    }
    // `<name>__<hash>`
    is_hash_tail(tail).then_some((head, None))
}

/// Reads an `X<HH>` escape at the start of `s`. `mangle` never escapes ASCII
/// letters, digits or `_` this way.
fn hex_escape(s: &[u8]) -> Option<u8> {
    let digit = |b: u8| match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    };
    match s {
        [b'X', hi, lo, ..] => {
            let byte = digit(*hi)? * 16 + digit(*lo)?;
            let plain = byte.is_ascii_alphanumeric() || byte == b'_' || byte.is_ascii_control();
            (!plain).then_some(byte)
        }
        _ => None,
    }
}

/// Decodes a body made of nothing but operator words and escapes.
fn decode_operator(body: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        if let Some((word, c)) = WORDS.iter().find(|(word, _)| rest.starts_with(word)) {
            out.push(*c as u8);
            rest = &rest[word.len()..];
        } else {
            out.push(hex_escape(rest.as_bytes())?);
            rest = &rest[3..];
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Decodes the `X<HH>` escapes in an identifier and keeps everything else,
/// reporting whether there was any escape.
fn decode_escapes(body: &str) -> (Vec<u8>, bool) {
    let bytes = body.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut escaped = false;
    let mut i = 0;
    while i < bytes.len() {
        match hex_escape(&bytes[i..]) {
            Some(byte) => {
                out.push(byte);
                escaped = true;
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    (out, escaped)
}

/// Reverses `mangle` as far as the module documentation describes.
fn decode_name(name: &str) -> Option<String> {
    if !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return None;
    }
    if !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // Without a trailing `_` the name holds no words or escapes.
    let Some(body) = name.strip_suffix('_') else {
        return Some(name.to_string());
    };

    if let Some(hook) = body.strip_prefix("eq") {
        if HOOKS.contains(&hook) {
            return Some(format!("={hook}"));
        }
    }
    let bytes = if let Some(operator) = decode_operator(body) {
        operator
    } else if let Some(field) = body.strip_suffix("eq").filter(|f| !f.is_empty()) {
        let (mut bytes, _) = decode_escapes(field);
        bytes.push(b'=');
        bytes
    } else {
        let (bytes, escaped) = decode_escapes(body);
        if !escaped {
            return None;
        }
        bytes
    };
    let decoded = String::from_utf8(bytes).ok()?;
    (!decoded.chars().any(char::is_control)).then_some(decoded)
}

/// Demangles a Nim symbol into `module.name`. The mangling carries no
/// signature, so the options have no effect.
pub(crate) fn demangle(symbol: &str, _opts: DemangleOptions) -> Option<String> {
    if symbol.len() > MAX_SYMBOL_LEN {
        return None;
    }
    // Mach-O adds an underscore; no Nim identifier starts with one.
    let symbol = symbol.strip_prefix('_').unwrap_or(symbol);
    let (name, module) = split(symbol)?;
    let name = decode_name(name)?;
    Some(match module {
        Some(module) => {
            let path = module.replace('Z', "/").replace('O', ".");
            format!("{path}.{name}")
        }
        None => name,
    })
}
