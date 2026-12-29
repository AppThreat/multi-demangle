//! Haskell (GHC) symbol demangling.
//!
//! GHC names a top-level entity `<unit>_<Module>_<name>_<kind>`, with each of
//! the first three parts Z-encoded so that none of them contains `_`. The unit
//! is omitted for the main program's modules. It is rendered as
//! `unit:Module.name`, or `Module.name` for the main unit:
//! `base_GHCziBase_map_info` is `base:GHC.Base.map`. The unit id keeps any
//! version and hash it carries.
//!
//! The kind suffix (`info`, `closure`, `entry`, `slow`, `con_info`,
//! `con_entry`, `closure_tbl`, `bytes`, `ct`) is **dropped**. It says which of
//! the several objects GHC emits for one entity the symbol is, so
//! `base_GHCziBase_map_info` and `base_GHCziBase_map_closure` render the same.
//! Keep the mangled name when that distinction matters.
//!
//! Z-encoding writes punctuation as `z` or `Z` followed by a letter (`zi` is
//! `.`, `zu` is `_`, `ZC` is `:`), tuples as `Z<arity>T` or `Z<arity>H`, and
//! other characters as `z<hex>U`. An unknown escape rejects the symbol.
//!
//! Local labels, runtime system symbols such as `stg_upd_frame_info`, and the
//! usage-site constructor tables of `-fdistinct-constructor-tables` are not
//! demangled.
//!
//! Sources:
//! <https://github.com/ghc/ghc/blob/master/libraries/ghc-boot/GHC/Utils/Encoding.hs>,
//! <https://github.com/ghc/ghc/blob/master/compiler/GHC/Cmm/CLabel.hs> (`ppIdFlavor`),
//! <https://github.com/ghc/ghc/blob/master/compiler/GHC/Unit/Types.hs> (`pprModule`).
//!
//! # Auto-detection
//!
//! Haskell is **explicit-request-only**: `a_B_c_info` is an ordinary C
//! identifier. Use [`crate::demangle_as`] when the symbol is known to come
//! from GHC.
//!
//! # Examples
//!
//! ```
//! # #[cfg(feature = "haskell")] {
//! use multi_demangle::{demangle_as, DemangleOptions};
//!
//! assert_eq!(
//!     demangle_as("haskell", "base_GHCziBase_map_info", DemangleOptions::complete()),
//!     Some("base:GHC.Base.map".to_string())
//! );
//! # }
//! ```

// Without the feature nothing calls into this module.
#![cfg_attr(not(feature = "haskell"), allow(dead_code))]

use crate::DemangleOptions;

/// Longest symbol that is examined; longer input is rejected. It also bounds
/// the output, since no escape expands more than a tuple of the largest arity.
const MAX_SYMBOL_LEN: usize = 16 * 1024;

/// GHC's largest tuple (`mAX_TUPLE_SIZE`).
const MAX_TUPLE_ARITY: u32 = 64;

/// Suffixes of two underscore-separated words, tried before the single words.
const LONG_SUFFIXES: &[&str] = &["_con_info", "_con_entry", "_closure_tbl"];

/// Single-word suffixes.
const SUFFIXES: &[&str] = &["_info", "_closure", "_entry", "_slow", "_bytes", "_ct"];

/// Appends the tuple constructor `()`, `(,)`, `(##)`, `(#,#)` and so on.
fn push_tuple(out: &mut String, arity: u32, unboxed: bool) -> Option<()> {
    // There is no one-element tuple in this notation.
    if arity == 1 || arity > MAX_TUPLE_ARITY {
        return None;
    }
    out.push('(');
    if unboxed {
        out.push('#');
    }
    for _ in 1..arity {
        out.push(',');
    }
    if unboxed {
        out.push('#');
    }
    out.push(')');
    Some(())
}

/// Reverses GHC's `zEncodeString`, rejecting escapes it never produces.
fn z_decode(encoded: &str) -> Option<String> {
    let mut out = String::with_capacity(encoded.len());
    let mut chars = encoded.chars();
    while let Some(c) = chars.next() {
        match c {
            'Z' => {
                let next = chars.next()?;
                if let Some(first) = next.to_digit(10) {
                    let mut arity = first;
                    let unboxed = loop {
                        match chars.next()? {
                            'T' => break false,
                            'H' => break true,
                            d => {
                                arity = arity.checked_mul(10)?.checked_add(d.to_digit(10)?)?;
                            }
                        }
                    };
                    push_tuple(&mut out, arity, unboxed)?;
                } else {
                    out.push(match next {
                        'L' => '(',
                        'R' => ')',
                        'M' => '[',
                        'N' => ']',
                        'C' => ':',
                        'Z' => 'Z',
                        _ => return None,
                    });
                }
            }
            'z' => {
                let next = chars.next()?;
                if let Some(first) = next.to_digit(10) {
                    let mut code = first;
                    loop {
                        match chars.next()? {
                            'U' => break,
                            d => {
                                code = code.checked_mul(16)?.checked_add(d.to_digit(16)?)?;
                            }
                        }
                    }
                    out.push(char::from_u32(code).filter(|c| !c.is_control())?);
                } else {
                    out.push(match next {
                        'z' => 'z',
                        'a' => '&',
                        'b' => '|',
                        'c' => '^',
                        'd' => '$',
                        'e' => '=',
                        'g' => '>',
                        'h' => '#',
                        'i' => '.',
                        'l' => '<',
                        'm' => '-',
                        'n' => '!',
                        'p' => '+',
                        'q' => '\'',
                        'r' => '\\',
                        's' => '/',
                        't' => '*',
                        'u' => '_',
                        'v' => '%',
                        _ => return None,
                    });
                }
            }
            c if c.is_ascii_alphanumeric() => out.push(c),
            _ => return None,
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Whether `module` is a dotted module name. `:Main` is the module GHC
/// generates around `main`.
fn is_module_name(module: &str) -> bool {
    module == ":Main"
        || module.split('.').all(|part| {
            part.starts_with(char::is_uppercase)
                && part
                    .chars()
                    .all(|c| c.is_alphanumeric() || c == '_' || c == '\'')
        })
}

fn is_unit_id(unit: &str) -> bool {
    unit.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_' | '+'))
}

/// Renders the symbol without its suffix.
fn render(stem: &str) -> Option<String> {
    let mut parts = stem.split('_');
    let first = parts.next()?;
    let second = parts.next()?;
    let third = parts.next();
    if parts.next().is_some() {
        return None;
    }
    let (unit, module, name) = match third {
        Some(third) => (Some(first), second, third),
        None => (None, first, second),
    };
    let module = z_decode(module).filter(|m| is_module_name(m))?;
    let name = z_decode(name)?;
    match unit {
        Some(unit) => {
            let unit = z_decode(unit).filter(|u| is_unit_id(u))?;
            Some(format!("{unit}:{module}.{name}"))
        }
        None => Some(format!("{module}.{name}")),
    }
}

/// Demangles a GHC symbol into `unit:Module.name`. The mangling carries no
/// types, so the options have no effect.
pub(crate) fn demangle(symbol: &str, _opts: DemangleOptions) -> Option<String> {
    if symbol.len() > MAX_SYMBOL_LEN {
        return None;
    }
    // Mach-O adds an underscore.
    let symbol = symbol.strip_prefix('_').unwrap_or(symbol);
    LONG_SUFFIXES
        .iter()
        .chain(SUFFIXES)
        .filter_map(|suffix| symbol.strip_suffix(suffix))
        .find_map(render)
}
