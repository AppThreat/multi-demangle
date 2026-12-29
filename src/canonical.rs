//! Canonical function names, for matching the same function between a source
//! call graph and a binary.
//!
//! A canonical name is a `crate::module::Type::method` path without generic
//! arguments, lifetimes, reference and mutability markers, compiler hashes, or
//! `.llvm.N` counters. Every monomorphization of a generic function therefore
//! maps to the one definition it came from. The rules follow OWASP blint's
//! `callgraph/canon.py`.
//!
//! Every pass here is linear in the input or bounded by a constant depth,
//! because symbol names are untrusted.

use symbolic_common::{Language, Name};

use crate::structured::{
    find_top_level, implementing_type, matching_angle_end, opaque_token_len, peel_qualified_self,
    split_llvm_counter, split_rust_segments, split_special_name, strip_type_markers,
    MAX_QUALIFIED_SELF_DEPTH,
};
use crate::{
    classify_symbol, is_maybe_objc, is_msvc_type_descriptor, matching_paren_end, Demangle,
    DemangleOptions, Normalizer, SymbolStatus,
};

/// Returns the canonical name of `symbol`, or `None` when nothing usable
/// remains of it.
///
/// `symbol` is either a mangled symbol or an already demangled path. When
/// linker decorations (`@plt`, ELF versions, `__imp_`) keep a mangled symbol
/// from demangling, it is retried once after [`Normalizer::matching`]. A name
/// that is not mangled in a known scheme is canonicalized as it stands.
///
/// * Rust: `<Type as Trait>::m` and `<impl Trait for Type>::m` become
///   `Type::m`, closures are spelled `{{closure}}` under both mangling schemes,
///   and vtable shims collapse into the function they forward to.
/// * C++: template arguments, parameter lists, return types, and ABI tags are
///   removed, while operator names such as `operator<<` stay intact. Vtables
///   and typeinfo name no function and give `None`.
/// * Objective-C selectors are returned unchanged.
///
/// # Examples
///
/// ```
/// # #[cfg(all(feature = "cpp", feature = "rust"))] {
/// use multi_demangle::canonical_name;
///
/// assert_eq!(
///     canonical_name("<alloc::vec::Vec<u8> as core::ops::drop::Drop>::drop").as_deref(),
///     Some("alloc::vec::Vec::drop")
/// );
/// assert_eq!(
///     canonical_name("_ZN3std2io4Read11read_to_end17hb85a0f6802e14499E").as_deref(),
///     Some("std::io::Read::read_to_end")
/// );
/// assert_eq!(
///     canonical_name("std::operator<< <char>(std::ostream&, char)").as_deref(),
///     Some("std::operator<<")
/// );
/// # }
/// ```
pub fn canonical_name(symbol: &str) -> Option<String> {
    let symbol = symbol.trim();
    // Mach-O names the initial value of a thread local after the variable.
    let symbol = symbol.strip_suffix("$tlv$init").unwrap_or(symbol);
    if symbol.is_empty() {
        return None;
    }
    if is_maybe_objc(symbol) {
        return Some(symbol.to_string());
    }
    // An RTTI type name is a type, not a function.
    if is_msvc_type_descriptor(symbol) {
        return None;
    }
    if let Some(canonical) = from_mangled(symbol) {
        return canonical;
    }

    let cleaned = Normalizer::matching().normalize(symbol);
    let cleaned = cleaned.trim();
    if cleaned != symbol {
        if let Some(canonical) = from_mangled(cleaned) {
            return canonical;
        }
        // The normalizer rewrites `..` and `$` sequences, so its output
        // replaces a readable path only when there is decoration to remove.
        if symbol.contains('$') || matches!(classify_symbol(symbol), SymbolStatus::Decorated { .. })
        {
            return from_path(cleaned);
        }
    }
    from_path(symbol)
}

/// The canonical name of a mangled symbol. The outer `None` means that no
/// demangler accepted it, the inner one that it names no function.
fn from_mangled(symbol: &str) -> Option<Option<String>> {
    let name = Name::from(symbol);
    let demangled = name.demangle(DemangleOptions::name_only())?;
    if demangled == symbol {
        return None;
    }
    Some(match name.detect_language() {
        Language::Rust => rust_path(&demangled),
        Language::Cpp | Language::ObjCpp => cpp_path(&demangled),
        // Swift, D, Kotlin/Native, and Scala Native keep their own notation.
        _ => dotted_path(&demangled),
    })
}

/// Whether `c` can be part of an identifier.
fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Canonicalizes a rendering of one of the languages with dotted paths. Only
/// generic arguments and the specialization marker are removed: argument
/// labels tell Swift overloads apart, and descriptive renderings such as
/// `type metadata for T` must not collapse onto `T`.
fn dotted_path(rendering: &str) -> Option<String> {
    let mut rest = rendering
        .strip_prefix("specialized ")
        .unwrap_or(rendering)
        .trim();
    let mut out = String::with_capacity(rest.len());
    while let Some(ch) = rest.chars().next() {
        // Swift writes `name<T>` and D writes `name!(T)`; an operator such as
        // `.< infix` follows no identifier.
        let end = if ch == '<' && out.ends_with(is_word) {
            matching_angle_end(rest, 0).map(|close| close + 1)
        } else if rest.starts_with("!(") {
            matching_paren_end(rest, 1)
        } else {
            None
        };
        match end {
            Some(end) => rest = &rest[end..],
            // Stopping at the first unbalanced group keeps the pass linear.
            None if (ch == '<' && out.ends_with(is_word)) || rest.starts_with("!(") => {
                out.push_str(rest);
                break;
            }
            None => {
                out.push(ch);
                rest = &rest[ch.len_utf8()..];
            }
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The canonical name of an already demangled path, in Rust or C++ notation.
fn from_path(path: &str) -> Option<String> {
    let rust = path.starts_with('<')
        || ["::<", "{closure#", "{{", "{shim:", " as "]
            .iter()
            .any(|marker| path.contains(marker));
    let cpp = split_special_name(path).is_some()
        || ["(", "operator", "[abi:", "[clone "]
            .iter()
            .any(|marker| path.contains(marker));
    if cpp && !rust {
        cpp_path(path)
    } else {
        rust_path(path)
    }
}

/// Canonicalizes a path in Rust notation.
fn rust_path(path: &str) -> Option<String> {
    let mut current = split_llvm_counter(path).0;
    let mut tails = Vec::new();
    while let Some((self_type, rest)) = peel_qualified_self(current) {
        if tails.len() == MAX_QUALIFIED_SELF_DEPTH {
            return None;
        }
        tails.push(rest);
        current = self_type;
    }

    let mut parts = Vec::new();
    if tails.is_empty() {
        push_segments(&mut parts, current, 0);
    } else {
        push_self_type(&mut parts, current, 0);
        for tail in tails.into_iter().rev() {
            push_segments(&mut parts, tail, 0);
        }
    }
    trim_clone_suffix(&mut parts);
    (!parts.is_empty()).then(|| parts.join("::"))
}

/// Appends the canonical form of each segment of a Rust path to `parts`.
fn push_segments(parts: &mut Vec<String>, path: &str, depth: usize) {
    for segment in split_rust_segments(path) {
        // `a::<impl Trait for Type>::m` names a method of `Type`, so the
        // module that holds the impl block is replaced by the type.
        if let Some((inner, "")) = segment
            .starts_with('<')
            .then(|| matching_angle_end(&segment, 0))
            .flatten()
            .map(|close| (&segment[1..close], &segment[close + 1..]))
        {
            if inner.starts_with("impl ") || find_top_level(inner, " as ").is_some() {
                parts.clear();
                push_self_type(parts, implementing_type(inner), depth + 1);
                continue;
            }
        }
        // The legacy crate hash is a segment of its own.
        if !parts.is_empty() && is_hash_segment(&segment) {
            continue;
        }
        // v0 spells a vtable shim as a child of the function it forwards to.
        if segment.starts_with("{shim:") {
            continue;
        }
        let cleaned = clean_segment(&segment);
        if !cleaned.is_empty() {
            parts.push(cleaned);
        }
    }
}

/// Appends the canonical form of an implementing type to `parts`.
fn push_self_type(parts: &mut Vec<String>, self_type: &str, depth: usize) {
    if depth > MAX_QUALIFIED_SELF_DEPTH {
        return;
    }
    let mut ty = strip_type_markers(self_type);
    // `dyn for<'a> Trait<'a> + Send` is matched by its principal trait.
    if let Some(open) = ty.strip_prefix("for").filter(|rest| rest.starts_with('<')) {
        if let Some(close) = matching_angle_end(open, 0) {
            ty = open[close + 1..].trim_start();
        }
    }
    if let Some(plus) = find_top_level(ty, " + ") {
        ty = &ty[..plus];
    }

    let segments = split_rust_segments(ty);
    if segments.iter().all(|s| find_top_level(s, " ").is_none()) {
        push_segments(parts, ty, depth);
    } else {
        // A type that is not a path, such as `fn(u8) -> u8`.
        parts.push(clean_segment(ty));
    }
}

/// Removes generic arguments, lifetimes, and reference markers from one path
/// segment, and gives closures and shims their scheme-independent spelling.
fn clean_segment(segment: &str) -> String {
    let mut text = String::with_capacity(segment.len());
    let mut depth = 0usize;
    let mut idx = 0usize;
    while let Some(ch) = segment[idx..].chars().next() {
        if let Some(len) = opaque_token_len(segment, idx) {
            if depth == 0 {
                text.push_str(&segment[idx..idx + len]);
            }
            idx += len;
            continue;
        }
        idx += ch.len_utf8();
        match ch {
            '<' => depth += 1,
            '>' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            '&' => {}
            // A lifetime; character literals were consumed above.
            '\'' => {
                idx += segment[idx..]
                    .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .unwrap_or(segment.len() - idx);
            }
            _ => text.push(ch),
        }
    }

    if text.starts_with("{closure#") {
        return "{{closure}}".to_string();
    }
    for shim in ["{{vtable.shim}}", "{{reify.shim}}"] {
        if let Some(stripped) = text.strip_suffix(shim) {
            text.truncate(stripped.len());
        }
    }
    compact_spaces(&text)
}

/// Drops `mut`, `const`, and `dyn` keywords left in a type, and every space
/// that does not separate two words.
fn compact_spaces(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut space = false;
    for word in text.split(' ') {
        let word = word.strip_suffix("*const").unwrap_or(word);
        let word = word.strip_suffix("*mut").unwrap_or(word);
        if matches!(word, "mut" | "dyn" | "") {
            continue;
        }
        if space && out.ends_with(is_word) && word.starts_with(is_word) {
            out.push(' ');
        }
        out.push_str(word);
        space = true;
    }
    out
}

/// Whether a segment is a legacy Rust hash, `h` and at least eight hex digits.
fn is_hash_segment(segment: &str) -> bool {
    segment.strip_prefix('h').is_some_and(|hex| {
        hex.len() >= 8 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
    })
}

/// Removes a compiler clone suffix such as `.cold`, `.isra.0`, or `.2312`
/// from the last segment.
fn trim_clone_suffix(parts: &mut [String]) {
    let Some(last) = parts.last_mut() else {
        return;
    };
    let Some((name, suffix)) = last.split_once('.') else {
        return;
    };
    let is_clone = suffix.split('.').all(|part| {
        matches!(
            part,
            "cold" | "warm" | "isra" | "constprop" | "part" | "specialized" | "lto_priv"
        ) || (!part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
    });
    if is_clone && !name.is_empty() && name.chars().all(|c| is_word(c) || "{}#".contains(c)) {
        let len = name.len();
        last.truncate(len);
    }
}

/// The punctuation and keyword operators that can follow `operator`, longest
/// first.
const OPERATORS: &[&str] = &[
    " delete[]",
    " co_await",
    " delete",
    " new[]",
    " new",
    "<<=",
    ">>=",
    "<=>",
    "->*",
    "()",
    "[]",
    "<<",
    ">>",
    "<=",
    ">=",
    "->",
    "==",
    "!=",
    "&&",
    "||",
    "++",
    "--",
    "+=",
    "-=",
    "*=",
    "/=",
    "%=",
    "&=",
    "|=",
    "^=",
    "\"\"",
    "+",
    "-",
    "*",
    "/",
    "%",
    "^",
    "&",
    "|",
    "~",
    "!",
    "=",
    "<",
    ">",
    ",",
];

/// Canonicalizes a name in C++ notation: template arguments, parameter lists,
/// qualifiers, ABI tags, and a leading return type are removed.
fn cpp_path(path: &str) -> Option<String> {
    let mut path = split_llvm_counter(path).0;
    // Thunks and guard variables are named after the entity they serve.
    if let Some((special, entity)) = split_special_name(path) {
        if special.is_type_metadata() {
            return None;
        }
        path = entity;
    }
    if ["`vftable'", "`vbtable'", "`RTTI"]
        .iter()
        .any(|table| path.contains(table))
    {
        return None;
    }

    let mut out = String::with_capacity(path.len());
    let mut angles = 0usize;
    let mut braces = 0usize;
    // Set inside `operator Type`, where spaces belong to the name.
    let mut conversion = false;
    let mut qualifiers_end = 0usize;
    let mut idx = 0usize;
    while let Some(ch) = path[idx..].chars().next() {
        let rest = &path[idx..];
        if angles == 0 {
            if rest.starts_with("(anonymous namespace)") {
                out.push_str("(anonymous namespace)");
                idx += "(anonymous namespace)".len();
                continue;
            }
            let after_word = out.ends_with(|c: char| c.is_alphanumeric() || c == '_');
            if let Some(tail) = rest.strip_prefix("operator").filter(|_| !after_word) {
                if let Some(op) = OPERATORS.iter().find(|op| {
                    // `operator newline_t` is a conversion, not `operator new`.
                    tail.strip_prefix(**op).is_some_and(|next| {
                        !op.starts_with(' ')
                            || !next.starts_with(|c: char| c.is_alphanumeric() || c == '_')
                    })
                }) {
                    out.push_str("operator");
                    out.push_str(op);
                    idx += "operator".len() + op.len();
                    continue;
                }
                if tail.starts_with(' ') {
                    conversion = true;
                    out.push_str("operator ");
                    idx += "operator ".len();
                    continue;
                }
            }
        }

        match ch {
            '(' => {
                // `void (*name(int))(char)`: the name is inside the group.
                if angles == 0 && rest.starts_with("(*") && !conversion {
                    out.clear();
                    idx += 2;
                    continue;
                }
                let Some(end) = matching_paren_end(rest, 0) else {
                    break;
                };
                idx += end;
                if angles == 0 {
                    conversion = false;
                    idx = skip_qualifiers(path, idx);
                }
                continue;
            }
            '-' if angles > 0 && rest.starts_with("->") => {
                idx += 2;
                continue;
            }
            '<' => angles += 1,
            '>' => angles = angles.saturating_sub(1),
            _ if angles > 0 => {}
            '[' if rest.starts_with("[abi:") || rest.starts_with("[clone ") => {
                let Some(end) = rest.find(']') else { break };
                idx += end + 1;
                continue;
            }
            ')' => {}
            // MSVC quotes its special names (`scalar deleting destructor').
            '{' | '`' => {
                braces += 1;
                out.push(ch);
            }
            '}' | '\'' => {
                braces = braces.saturating_sub(1);
                out.push(ch);
            }
            ' ' if braces == 0 => {
                // cpp_demangle keeps `const` on a member rendered without its
                // parameters. A run of qualifiers is measured once.
                if idx >= qualifiers_end {
                    qualifiers_end = skip_qualifiers(path, idx);
                    if qualifiers_end > idx && ends_component(path, qualifiers_end) {
                        idx = qualifiers_end;
                        continue;
                    }
                }
                // A space ends a return type, unless it only separates the
                // name from what follows it. The last space of a run decides.
                let next = &rest[1..];
                if conversion {
                    out.push(ch);
                } else if !next.is_empty()
                    && (!next.starts_with([' ', '<', '[', '&', '('])
                        || next.starts_with("(*")
                        || next.starts_with("(anonymous namespace)"))
                {
                    out.clear();
                }
            }
            _ => out.push(ch),
        }
        idx += ch.len_utf8();
    }

    let out = out.trim().trim_matches(':').trim();
    (!out.is_empty()).then(|| out.to_string())
}

/// Whether a path component ends at `idx`.
fn ends_component(path: &str, idx: usize) -> bool {
    path.get(idx..)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with("::"))
}

/// Advances past the qualifiers that may follow a parameter list.
fn skip_qualifiers(path: &str, mut idx: usize) -> usize {
    while let Some(rest) = path.get(idx..) {
        let Some(next) = [" const", " volatile", " noexcept", " &&", " &"]
            .iter()
            .find_map(|qualifier| rest.strip_prefix(qualifier))
        else {
            break;
        };
        idx = path.len() - next.len();
    }
    idx
}

#[cfg(test)]
mod test {
    use super::*;

    fn check(cases: &[(&str, &str)]) {
        for (input, expected) in cases {
            assert_eq!(
                canonical_name(input).as_deref(),
                Some(*expected),
                "input: {input}"
            );
        }
    }

    #[test]
    fn rust_paths() {
        check(&[
            (
                "std::io::Read::read_to_end::hb85a0f6802e14499",
                "std::io::Read::read_to_end",
            ),
            (
                "core::ptr::drop_in_place<alloc::vec::Vec<u8>>::h41b828a7ca01b8c4.llvm.12153207245666130899",
                "core::ptr::drop_in_place",
            ),
            (
                "wasmparser::validator::operators::OperatorValidatorTemp<R>::label_types",
                "wasmparser::validator::operators::OperatorValidatorTemp::label_types",
            ),
            ("<a::Sub as core::fmt::Debug>::fmt", "a::Sub::fmt"),
            ("<impl a::Tr for b::Ty<T>>::m", "b::Ty::m"),
            ("<&'a mut b::Ty as a::Tr>::m", "b::Ty::m"),
            ("<<a::A as a::T>::B as a::U>::m", "a::A::B::m"),
            ("core::num::<impl u8>::unchecked_add", "u8::unchecked_add"),
            ("<u8>::unchecked_add", "u8::unchecked_add"),
            ("<dyn a::Gt<u8> + core::marker::Send as a::Tr>::m", "a::Gt::m"),
            ("<[u8; 4] as a::Tr>::m", "[u8;4]::m"),
            ("<(u8, &mut u8) as a::Tr>::m", "(u8,u8)::m"),
            ("<fn(u8) -> u8 as a::Tr>::m", "fn(u8)->u8::m"),
            ("<*const u8 as a::Tr>::m", "u8::m"),
            ("s::cg2::<true, -3, '<'>::f", "s::cg2::f"),
            ("s::gen::<fn(u8) -> u8>", "s::gen"),
            ("memcpy@plt", "memcpy"),
            ("__imp_CreateFileW", "CreateFileW"),
            ("memcpy@GLIBC_2.14", "memcpy"),
            ("foo::bar.cold", "foo::bar"),
            ("a::VAL.0$tlv$init", "a::VAL"),
            ("libc.so.6", "libc.so.6"),
            ("a::b::c.isra.0.cold", "a::b::c"),
            ("_start", "_start"),
        ]);
    }

    #[test]
    fn closures_and_shims_agree_between_schemes() {
        check(&[
            (
                "a::outer::{{closure}}::{{closure}}",
                "a::outer::{{closure}}::{{closure}}",
            ),
            (
                "a::outer::<u32>::{closure#0}::{closure#1}",
                "a::outer::{{closure}}::{{closure}}",
            ),
            (
                "core::ops::FnOnce::call_once{{vtable.shim}}",
                "core::ops::FnOnce::call_once",
            ),
            (
                "<a::f::{closure#0} as core::ops::FnOnce<()>>::call_once::{shim:vtable#0}",
                "a::f::{{closure}}::call_once",
            ),
        ]);
    }

    #[cfg(feature = "rust")]
    #[test]
    fn rust_mangled() {
        check(&[
            (
                "__RINvMsk_NtCsknDr5v74dwp_5alloc3vecINtB6_3VechE14extend_trustedINtNtNtNtCsaHfKWZq67oM_4core4iter8adapters3map3MapINtNtNtB17_3ops5range5RangehENCNvCshzMH9ZJLpRX_1r5apply0EEB2j_",
                "alloc::vec::Vec::extend_trusted",
            ),
            (
                "_ZN3std2io4Read11read_to_end17hb85a0f6802e14499E@@VERS_1",
                "std::io::Read::read_to_end",
            ),
        ]);
    }

    #[test]
    fn cpp_names() {
        check(&[
            ("foo::bar(int) const", "foo::bar"),
            ("main::$_0::operator() const", "main::$_0::operator()"),
            (
                "f::{lambda()#1}::operator() const::{lambda()#1}::operator() const",
                "f::{lambda#1}::operator()::{lambda#1}::operator()",
            ),
            ("void foo::bar<int>(int)", "foo::bar"),
            (
                "std::vector<int, std::allocator<int> >::push_back(int const&)",
                "std::vector::push_back",
            ),
            (
                "std::operator<< <char>(std::ostream&, char)",
                "std::operator<<",
            ),
            ("A::operator<(A const&) const", "A::operator<"),
            ("A::operator<=>(A const&) const", "A::operator<=>"),
            ("A<B>::operator->()", "A::operator->"),
            ("A::operator()(int)", "A::operator()"),
            ("A::operator bool() const", "A::operator bool"),
            (
                "A::operator std::vector<int><int>()",
                "A::operator std::vector",
            ),
            ("A::operator new(unsigned long)", "A::operator new"),
            ("(anonymous namespace)::f(int)", "(anonymous namespace)::f"),
            (
                "void (anonymous namespace)::f<int>()",
                "(anonymous namespace)::f",
            ),
            (
                "f()::{lambda(int)#1}::operator()(int) const",
                "f::{lambda#1}::operator()",
            ),
            ("foo[abi:cxx11](int) [clone .cold]", "foo"),
            ("void (*signal_like(int))(int)", "signal_like"),
            (
                "Foo::`scalar deleting destructor'(unsigned int)",
                "Foo::`scalar deleting destructor'",
            ),
        ]);
    }

    #[cfg(feature = "cpp")]
    #[test]
    fn cpp_mangled() {
        check(&[
            ("_ZN3foo3barEv", "foo::bar"),
            ("_Z1hic@GLIBC_2.2.5", "h"),
            ("__ZlsRSoi", "operator<<"),
        ]);
        assert_eq!(canonical_name("_ZTVN3foo3BarE"), None);
        assert_eq!(canonical_name("_ZTC1D0_1B"), None);
    }

    #[test]
    fn cpp_special_names() {
        check(&[
            ("non-virtual thunk to foo::Bar::run(int)", "foo::Bar::run"),
            ("virtual thunk to foo::Bar::run(int)", "foo::Bar::run"),
            (
                "covariant return thunk to foo::Bar::clone() const",
                "foo::Bar::clone",
            ),
            ("guard variable for f()::x", "f::x"),
            ("reference temporary #0 for foo::x", "foo::x"),
            ("TLS init function for foo::x", "foo::x"),
        ]);
        for input in [
            "vtable for foo::Bar",
            "construction vtable for B-in-D",
            "typeinfo name for foo::Bar",
            ".?AVBar@foo@@",
        ] {
            assert_eq!(canonical_name(input), None, "input: {input}");
        }
    }

    #[test]
    fn nothing_usable() {
        for input in ["", "   ", "::", "<>"] {
            assert_eq!(canonical_name(input), None, "input: {input:?}");
        }
    }

    #[test]
    fn hostile_input_is_bounded() {
        let pieces = [
            "<", ">", "(", ")", "[", "]", "::", " as ", "impl ", " -> ", "'", "\"", "\\\"", "é",
            "operator", "&", "{", "$LT$", "::<", "(*", " ", " const", "a<", "!(", "`",
        ];
        for piece in pieces {
            canonical_name(&piece.repeat(20_000));
            canonical_name(&format!("a::{}", piece.repeat(20_000)));
            for other in pieces {
                canonical_name(&format!("{piece}{other}").repeat(50));
                canonical_name(&format!("<{piece}é{other}>::m"));
            }
        }
    }
}
