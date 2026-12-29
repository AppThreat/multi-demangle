//! OCaml demangler integration tests. The inputs here that are not in
//! `tests/corpus/ocaml_symbols.txt` are composed from the encoding rules.
#![cfg(feature = "ocaml")]

use multi_demangle::{demangle_as, DemangleOptions};
use similar_asserts::assert_eq;

fn ocaml(symbol: &str) -> Option<String> {
    demangle_as("ocaml", symbol, DemangleOptions::complete())
}

#[test]
fn test_ocaml_separators_and_escapes() {
    for (symbol, expected) in [
        ("camlList__map_270", "List.map"),
        ("_camlList__map_270", "List.map"),
        ("camlStdlib__List.map_270", "Stdlib.List.map"),
        // `$` as the separator, including before a name that begins with two
        // hex digits.
        ("camlList$map_270", "List.map"),
        ("camlList$add_1", "List.add"),
        ("camlList$$2b_1", "List.+"),
        ("camlList$$$2b_1", "List.+"),
        ("camlList$$$5e$$5e_1", "List.^^"),
        ("camlM.$c3$a9t$c3$a9_1", "M.été"),
        ("camlM$$$c3$$a9_1", "M.é"),
        ("camlList$map$$27_1", "List.map'"),
        ("camlFoo", "Foo"),
        ("camlFoo_1", "Foo_1"),
        ("camlFoo__data_begin", "Foo.data_begin"),
        ("camlFoo__1", "Foo.1"),
    ] {
        assert_eq!(ocaml(symbol).as_deref(), Some(expected), "for {symbol}");
    }
}

#[test]
fn test_ocaml_rejects_runtime_and_malformed_symbols() {
    for symbol in [
        "",
        "_",
        "caml",
        "caml_alloc",
        "caml_apply2",
        "caml_startup__data_begin",
        "camlinternalOO",
        "camel",
        "camlÉ__x_1",
        "camlFoo.",
        "camlFoo..bar_1",
        "camlFoo$",
        "camlFoo__é_1",
        "camlFoo.$0a_1",
        "camlFoo.$c3_1",
        "camlFoo bar",
        "camlFoo.bar@plt",
        "Java_a_b",
    ] {
        assert_eq!(ocaml(symbol), None, "for {symbol}");
    }
    assert_eq!(ocaml(&format!("camlA.{}", "a".repeat(100_000))), None);
}
