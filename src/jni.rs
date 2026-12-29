//! Java Native Interface (JNI) symbol demangling.
//!
//! A native method is implemented by a function named `Java_`, the mangled
//! fully qualified class name, `_`, and the mangled method name. An overloaded
//! native method appends `__` and the mangled argument descriptors (the return
//! type is not part of the name). The escapes are `_1` for `_`, `_2` for `;`,
//! `_3` for `[` and `_0xxxx` for any other UTF-16 code unit, written in
//! lowercase hex.
//!
//! The result is `pkg.Class.method`. When the symbol has a signature and
//! parameters are requested it is followed by the argument types,
//! `pkg.Class.method(int, java.lang.String[])`. A symbol without a signature
//! has no parentheses, because its arguments are unknown. A nested class keeps
//! its binary name, `Outer$Inner`.
//!
//! Sources:
//! <https://docs.oracle.com/en/java/javase/21/docs/specs/jni/design.html#resolving-native-method-names>
//! and, for the descriptors,
//! <https://docs.oracle.com/javase/specs/jvms/se21/html/jvms-4.html#jvms-4.3.2>.
//!
//! # Auto-detection
//!
//! JNI is **explicit-request-only**: `Java_a_b` is an ordinary C identifier,
//! and C libraries use the `Java_` prefix for helpers too. Use
//! [`crate::demangle_as`] when the symbol is known to implement a native
//! method.
//!
//! # Examples
//!
//! ```
//! # #[cfg(feature = "jni")] {
//! use multi_demangle::{demangle_as, DemangleOptions};
//!
//! assert_eq!(
//!     demangle_as("jni", "Java_p_q_r_A_f__ILjava_lang_String_2", DemangleOptions::complete()),
//!     Some("p.q.r.A.f(int, java.lang.String)".to_string())
//! );
//! # }
//! ```

// Without the feature nothing calls into this module.
#![cfg_attr(not(feature = "jni"), allow(dead_code))]

use crate::DemangleOptions;

/// Longest symbol that is examined; longer input is rejected.
const MAX_SYMBOL_LEN: usize = 16 * 1024;

/// The most array dimensions the class file format allows.
const MAX_ARRAY_DIMENSIONS: usize = 255;

/// Reads the four lowercase hex digits of a `_0xxxx` escape.
fn code_unit(s: &[u8]) -> Option<u16> {
    let digits = s.get(..4)?;
    let mut value = 0u16;
    for &b in digits {
        let digit = match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            _ => return None,
        };
        value = value * 16 + u16::from(digit);
    }
    Some(value)
}

/// Reads the character written by one or two (a surrogate pair) `_0xxxx`
/// escapes, `s` starting after the first `_0`. Returns it with the number of
/// bytes consumed.
fn unicode_escape(s: &[u8]) -> Option<(char, usize)> {
    let mut units = vec![code_unit(s)?];
    let mut used = 4;
    if (0xd800..0xdc00).contains(&units[0]) {
        let low = s.get(4..)?.strip_prefix(b"_0")?;
        units.push(code_unit(low)?);
        used += 6;
    }
    let c = char::decode_utf16(units).next()?.ok()?;
    // Letters, digits, `_`, `;` and `[` are never written this way.
    let never_escaped = c.is_ascii_alphanumeric() || matches!(c, '_' | ';' | '[' | '/' | '.');
    (!never_escaped && !c.is_control()).then_some((c, used))
}

/// Undoes the escapes of a name or signature, turning each separating `_`
/// into `/`.
fn unescape(mangled: &str) -> Option<String> {
    let bytes = mangled.as_bytes();
    let mut out = String::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_alphanumeric() {
            out.push(char::from(b));
            i += 1;
            continue;
        }
        if b != b'_' {
            return None;
        }
        match bytes.get(i + 1) {
            Some(b'1') => out.push('_'),
            Some(b'2') => out.push(';'),
            Some(b'3') => out.push('['),
            Some(b'0') => {
                let (c, used) = unicode_escape(&bytes[i + 2..])?;
                out.push(c);
                i += used;
            }
            _ => {
                out.push('/');
                i += 1;
                continue;
            }
        }
        i += 2;
    }
    Some(out)
}

/// Splits the mangled text after `Java_` at the `__` before the signature. A
/// `_` followed by an escape (`__1`) is a separator and not that marker.
fn split_signature(mangled: &str) -> (&str, Option<&str>) {
    let bytes = mangled.as_bytes();
    let marker = bytes
        .windows(2)
        .enumerate()
        .position(|(i, w)| w == b"__" && !matches!(bytes.get(i + 2), Some(b'0'..=b'3')));
    match marker {
        Some(i) => (&mangled[..i], Some(&mangled[i + 2..])),
        None => (mangled, None),
    }
}

/// Whether `part` can be a Java identifier.
fn is_identifier(part: &str) -> bool {
    !part.is_empty()
        && !part.starts_with(|c: char| c.is_ascii_digit())
        && part.chars().all(|c| {
            if c.is_ascii() {
                c.is_ascii_alphanumeric() || c == '_' || c == '$'
            } else {
                !c.is_whitespace() && !c.is_control()
            }
        })
}

/// Turns `a/b/C` into `a.b.C`, checking every part.
fn dotted(path: &str) -> Option<String> {
    path.split('/')
        .all(is_identifier)
        .then(|| path.replace('/', "."))
}

/// Parses a list of field descriptors into Java type names.
fn parameter_types(mut descriptors: &str) -> Option<Vec<String>> {
    let mut types = Vec::new();
    while !descriptors.is_empty() {
        let element = descriptors.trim_start_matches('[');
        let dimensions = descriptors.len() - element.len();
        if dimensions > MAX_ARRAY_DIMENSIONS {
            return None;
        }
        let mut chars = element.chars();
        let mut name = match chars.next()? {
            'B' => "byte".to_string(),
            'C' => "char".to_string(),
            'D' => "double".to_string(),
            'F' => "float".to_string(),
            'I' => "int".to_string(),
            'J' => "long".to_string(),
            'S' => "short".to_string(),
            'Z' => "boolean".to_string(),
            'L' => {
                let (class, rest) = chars.as_str().split_once(';')?;
                chars = rest.chars();
                dotted(class)?
            }
            _ => return None,
        };
        for _ in 0..dimensions {
            name.push_str("[]");
        }
        types.push(name);
        descriptors = chars.as_str();
    }
    Some(types)
}

/// Demangles a JNI function name. `opts` controls whether the argument types
/// of an overloaded method are printed.
pub(crate) fn demangle(symbol: &str, opts: DemangleOptions) -> Option<String> {
    if symbol.len() > MAX_SYMBOL_LEN {
        return None;
    }
    // Mach-O adds an underscore.
    let symbol = symbol.strip_prefix('_').unwrap_or(symbol);
    let (name, signature) = split_signature(symbol.strip_prefix("Java_")?);
    let path = unescape(name)?;
    // A method needs a class.
    if !path.contains('/') {
        return None;
    }
    let mut out = dotted(&path)?;
    // The signature is validated even when it is not printed.
    if let Some(signature) = signature {
        let types = parameter_types(&unescape(signature)?)?;
        if opts.parameters {
            out.push('(');
            out.push_str(&types.join(", "));
            out.push(')');
        }
    }
    Some(out)
}
