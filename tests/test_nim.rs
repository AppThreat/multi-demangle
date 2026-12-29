//! Nim demangler integration tests. The inputs here that are not in
//! `tests/corpus/nim_symbols.txt` are composed from the encoding rules.
#![cfg(feature = "nim")]

use multi_demangle::{demangle_as, DemangleOptions};
use similar_asserts::assert_eq;

fn nim(symbol: &str) -> Option<String> {
    demangle_as("nim", symbol, DemangleOptions::complete())
}

#[test]
fn test_nim_symbol_forms() {
    for (symbol, expected) in [
        ("add__math_u5", "math.add"),
        ("add__math_c5", "math.add"),
        ("add_u5__math", "math.add"),
        ("add_c5__math", "math.add"),
        ("add__math_5", "math.add"),
        ("add__AbcdefghijklmnopqrstuB_2", "add"),
        ("add__ABCDEFGHIJKLMNOPQRSTUV_2system", "add"),
        ("_add__math_u5", "math.add"),
        ("eqeq___system_u5", "system.=="),
        ("eqeq__u5__system", "system.=="),
        ("dataeq___m_u1", "m.data="),
        ("eqcopy___m_u1", "m.=copy"),
        ("cafXC3XA9___m_u1", "m.café"),
        ("my_proc__pkgZfooObar_u1", "pkg/foo.bar.my_proc"),
    ] {
        assert_eq!(nim(symbol).as_deref(), Some(expected), "for {symbol}");
    }
}

#[test]
fn test_nim_rejects_malformed_input() {
    for symbol in [
        "",
        "_",
        "__",
        "add",
        "add__",
        "__math_u5",
        "add__math",
        "add__math_u",
        "add__Math_u5",
        "add__math_x5",
        "1add__math_u5",
        // A trailing `_` promises a word or an escape.
        "add___math_u5",
        // Not UTF-8 once decoded.
        "XC3___math_u5",
        // Control characters and lowercase hex are never written.
        "X0A___math_u5",
        "Xc3Xa9___math_u5",
        "add__abcdefghij",
        "héllo__math_u5",
        "add__möd_u5",
        "add.cold__math_u5",
        "_ZN3foo3barEv",
    ] {
        assert_eq!(nim(symbol), None, "for {symbol}");
    }
    assert_eq!(nim(&format!("{}__m_u1", "a".repeat(100_000))), None);
}
