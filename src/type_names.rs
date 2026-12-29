//! Demangling of C++ type names, the strings that run-time type information
//! keeps in stripped binaries.
//!
//! Two forms are handled. An Itanium `typeinfo name` string is a bare type
//! encoding such as `N3foo3barE` or `PKc`. An MSVC RTTI type descriptor name
//! is a `.` followed by a type, such as `.?AVbar@foo@@` or `.PEAVFoo@@`.
//!
//! Itanium encodings look like ordinary text (`i`, `3Foo`), so they are never
//! detected automatically and only [`demangle_type_name`] decodes them. The
//! MSVC `.?A` form cannot be mistaken for anything else, so
//! [`Demangle::demangle`](crate::Demangle::demangle) and
//! [`detect_language`](crate::detect_language) recognize it as well.

use crate::DemangleOptions;

/// Demangles the name of a C++ type as stored in run-time type information.
///
/// Accepts an Itanium type encoding, optionally preceded by the `*` with which
/// GCC marks the typeinfo name of a type with internal linkage (the `*` is
/// dropped), or an MSVC type descriptor name starting with `.`. The output
/// follows `c++filt -t` and `llvm-undname` respectively.
///
/// Returns `None` when the input is not exactly one type, when the result
/// would be too long, or when the backend (`cpp` or `msvc` feature) is not
/// compiled in. Mangled symbols such as `_ZTS3Foo` are not type names.
///
/// Because short words are valid Itanium encodings (`i` is `int`, `main` is
/// not), only pass strings that are known to name types.
///
/// # Examples
///
/// ```
/// use multi_demangle::demangle_type_name;
///
/// # #[cfg(feature = "cpp")]
/// assert_eq!(demangle_type_name("N3foo3barE").as_deref(), Some("foo::bar"));
/// # #[cfg(feature = "msvc")]
/// assert_eq!(demangle_type_name(".?AVbar@foo@@").as_deref(), Some("class foo::bar"));
/// assert_eq!(demangle_type_name("3Foo junk"), None);
/// ```
pub fn demangle_type_name(name: &str) -> Option<String> {
    if name.starts_with('.') {
        demangle_msvc_type_name(name, DemangleOptions::complete())
    } else {
        demangle_itanium_type(name.strip_prefix('*').unwrap_or(name))
    }
}

/// Bound on a rendered Itanium type, as for symbols: a huge number of
/// substitutions could otherwise lead to a "billion laughs" attack.
#[cfg(feature = "cpp")]
const MAX_ITANIUM_OUTPUT: usize = 4096;

/// Demangles an Itanium `<type>` encoding.
#[cfg(feature = "cpp")]
fn demangle_itanium_type(encoding: &str) -> Option<String> {
    use cpp_demangle::{DemangleOptions as CppOptions, Symbol};

    // `cpp_demangle` reads a bare type when the input has none of the symbol
    // prefixes, all of which start with an underscore. No type does.
    if encoding.starts_with('_') {
        return None;
    }
    // The default recursion limits are kept, unlike for symbols: a type name
    // is nothing but a type, and the higher limits need more stack than a
    // spawned thread has in a debug build.
    let symbol = Symbol::new(encoding).ok()?;
    let mut output = crate::BoundedString::new(MAX_ITANIUM_OUTPUT);
    symbol
        .structured_demangle(&mut output, &CppOptions::new())
        .ok()?;
    Some(output.into_inner())
}

#[cfg(not(feature = "cpp"))]
fn demangle_itanium_type(_encoding: &str) -> Option<String> {
    None
}

/// The longest decorated name that the Microsoft compiler emits.
#[cfg(feature = "msvc")]
const MSVC_MAX_INPUT: usize = 4096;

/// Bound on a rendered MSVC type, which back references can make much longer
/// than its encoding.
#[cfg(feature = "msvc")]
const MSVC_MAX_OUTPUT: usize = 16 * 1024;

/// Demangles an MSVC type descriptor name. Name-only options leave out the
/// `class`, `struct`, `union`, and `enum` keywords.
#[cfg(feature = "msvc")]
pub(crate) fn demangle_msvc_type_name(name: &str, opts: DemangleOptions) -> Option<String> {
    use msvc_demangler::{
        parse, serialize, DemangleFlags, Name, NameSequence, ParseResult, Symbol, Type,
    };

    if name.len() > MSVC_MAX_INPUT || name.chars().any(char::is_control) {
        return None;
    }
    let mut encoding = name.strip_prefix('.')?;
    // `?A` to `?D` give the qualifiers of the described type itself.
    let mut qualifiers = "";
    if let Some(rest) = encoding.strip_prefix('?') {
        qualifiers = match rest.bytes().next()? {
            b'A' => "",
            b'B' => " const",
            b'C' => " volatile",
            b'D' => " const volatile",
            _ => return None,
        };
        encoding = rest.get(1..)?;
    }
    if encoding.starts_with('?') {
        return None;
    }

    // `msvc_demangler` only parses whole symbols, and ignores what follows
    // one. The type is therefore read as the sole argument of a template that
    // scopes a variable. The variable's type is a class whose name holds a
    // control character, which the input cannot contain, so finding it in
    // place shows that the argument ended exactly where the input did.
    let wrapped = format!("?x@?$t@{encoding}@@3V\u{1}@@A");
    let parsed = parse(&wrapped).ok()?;
    let Type::Var(sentinel, ..) = &parsed.symbol_type else {
        return None;
    };
    let Type::Class(sentinel, _) = sentinel.as_ref() else {
        return None;
    };
    if sentinel.name != Name::NonTemplate(b"\x01") {
        return None;
    }
    let [Name::Template(_, arguments)] = parsed.symbol.scope.names.as_slice() else {
        return None;
    };
    let [described] = arguments.types.as_slice() else {
        return None;
    };

    let mut flags = DemangleFlags::COMPLETE | DemangleFlags::SPACE_AFTER_COMMA;
    if opts == DemangleOptions::name_only() {
        flags |= DemangleFlags::NO_CLASS_TYPE;
    }
    let unnamed = ParseResult {
        symbol: Symbol {
            name: Name::NonTemplate(b""),
            scope: NameSequence { names: Vec::new() },
        },
        symbol_type: described.clone(),
    };
    let rendered = serialize(&unnamed, flags);
    let rendered = rendered.trim();
    if rendered.is_empty() || rendered.len() > MSVC_MAX_OUTPUT {
        return None;
    }
    Some(format!("{rendered}{qualifiers}"))
}

#[cfg(not(feature = "msvc"))]
pub(crate) fn demangle_msvc_type_name(_name: &str, _opts: DemangleOptions) -> Option<String> {
    None
}
