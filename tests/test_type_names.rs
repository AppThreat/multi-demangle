//! Tests for C++ type names from run-time type information. The expected
//! strings were checked against `c++filt -t` and `llvm-undname`.

use multi_demangle::{demangle_type_name, detect_language, Demangle, DemangleOptions};
use similar_asserts::assert_eq;
use symbolic_common::{Language, Name};

fn assert_types(cases: &[(&str, &str)]) {
    for (input, expected) in cases {
        assert_eq!(
            demangle_type_name(input).as_deref(),
            Some(*expected),
            "{input}"
        );
    }
}

fn assert_rejected(inputs: &[&str]) {
    for input in inputs {
        assert_eq!(demangle_type_name(input), None, "{input:?}");
    }
}

#[test]
#[cfg(feature = "cpp")]
fn itanium_type_names() {
    // `c++filt` writes `>>` for the closing brackets and `'lambda'()` for
    // lambdas; these spellings follow the symbol demangler of this crate.
    assert_types(&[
        ("3Foo", "Foo"),
        ("N3foo3barE", "foo::bar"),
        (
            "St6vectorIiSaIiEE",
            "std::vector<int, std::allocator<int> >",
        ),
        ("Ss", "std::string"),
        ("PKc", "char const*"),
        ("i", "int"),
        ("Dn", "std::nullptr_t"),
        ("A10_i", "int [10]"),
        ("FviE", "void (int)"),
        ("M3Fooi", "int Foo::*"),
        ("N12_GLOBAL__N_13FooE", "(anonymous namespace)::Foo"),
        ("*N12_GLOBAL__N_13FooE", "(anonymous namespace)::Foo"),
        ("Z4mainEUlvE_", "main::{lambda()#1}"),
    ]);
}

#[test]
#[cfg(feature = "cpp")]
fn itanium_rejects_what_is_not_one_type() {
    assert_rejected(&[
        "",
        "*",
        "**3Foo",
        "3Foox",
        "3Foo ",
        "3Foo.cold",
        "4Foo",
        "N3fooE3",
        "T_",
        "S_",
        "_Z1fv",
        "*_Z1fv",
        "_ZTS3Foo",
        "_GLOBAL__I_a",
        "hello world",
    ]);
}

#[test]
#[cfg(feature = "cpp")]
fn itanium_type_names_are_never_detected() {
    for input in ["i", "3Foo", "N3foo3barE", "PKc", "St6vectorIiSaIiEE"] {
        assert_eq!(detect_language(input), None, "{input}");
        assert_eq!(multi_demangle::demangle(input), input);
    }
}

#[test]
#[cfg(feature = "msvc")]
fn msvc_type_names() {
    assert_types(&[
        (".?AVFoo@bar@@", "class bar::Foo"),
        (".?AUFoo@@", "struct Foo"),
        (".?ATU@@", "union U"),
        (".?AW4Color@@", "enum Color"),
        (".?AV?$vec@H@std@@", "class std::vec<int>"),
        (
            ".?AV?$basic_string@DU?$char_traits@D@std@@V?$allocator@D@2@@std@@",
            "class std::basic_string<char, struct std::char_traits<char>, \
             class std::allocator<char> >",
        ),
        (".?AV?$A@V?$B@H@@@@", "class A<class B<int> >"),
        (".?AV?$A@$0BA@@@", "class A<16>"),
        (".?AV?$A@$$V@@", "class A<>"),
        (
            ".?AV?$function@$$A6AXH@Z@std@@",
            "class std::function<void __cdecl (int)>",
        ),
        (".?AVX@?A0x1234abcd@@", "class `anonymous namespace'::X"),
        (
            ".?AV<lambda_1>@?0??main@@YAHXZ@",
            "class `int __cdecl main(void)'::`1'::<lambda_1>",
        ),
        (".?BVFoo@@", "class Foo const"),
        (".PEAVFoo@@", "class Foo *"),
        (".PEBVFoo@@", "class Foo const *"),
        (".AEAVFoo@@", "class Foo &"),
        (".PEAPEAX", "void * *"),
        (".PAH", "int *"),
        (".PEAY02H", "int (*)[3]"),
        (".P6AHH@Z", "int (__cdecl *)(int)"),
        (".H", "int"),
        ("._W", "wchar_t"),
        (".$$T", "std::nullptr_t"),
    ]);
}

#[test]
#[cfg(feature = "msvc")]
fn msvc_rejects_what_is_not_one_type() {
    assert_rejected(&[
        ".",
        ".?",
        ".?A",
        ".?AV",
        ".?AVFoo",
        ".?AVFoo@",
        ".?AVFoo@@@",
        ".?AVFoo@@junk",
        ".?AVFoo@@H",
        ".?AVFoo@@ ",
        ".?AVFoo@@\0",
        // Input that tries to close the wrapping symbol itself.
        ".H@@3HA",
        ".H@@3HAjunk",
        ".?ZVFoo@@",
        ".?é",
        ".é",
        ".rdata",
        ".text",
    ]);
}

#[test]
#[cfg(feature = "msvc")]
fn msvc_type_descriptors_are_detected() {
    let symbol = ".?AVFoo@bar@@";
    assert_eq!(detect_language(symbol), Some("cpp"));
    assert_eq!(Name::from(symbol).detect_language(), Language::Cpp);
    assert_eq!(multi_demangle::demangle(symbol), "class bar::Foo");
    assert_eq!(
        Name::from(symbol).demangle(DemangleOptions::name_only()),
        Some("bar::Foo".to_string())
    );
    let normalizer = multi_demangle::Normalizer::matching();
    assert_eq!(normalizer.normalize(symbol), symbol);
    // Pointer descriptors are only decoded on request.
    assert_eq!(detect_language(".PEAVFoo@@"), None);
}

/// Hostile input must neither overflow the stack nor exhaust memory, also on
/// a thread with the default stack size of a spawned thread.
#[test]
fn hostile_input_is_bounded() {
    let worker = std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(|| {
            let deep = [
                format!(".{}H", "PEA".repeat(100_000)),
                format!(".{}H", "PEA".repeat(1_000)),
                format!(".?AV{}B@{}", "?$A@V".repeat(600), "@@".repeat(600)),
                format!(".PEAY{}@H", "P".repeat(4_000)),
                "P".repeat(100_000) + "i",
                "N".repeat(100_000),
                format!("{}i", "A1_".repeat(100_000)),
            ];
            for input in &deep {
                assert_eq!(demangle_type_name(input), None);
            }
            // The same pointer chains as symbols.
            for symbol in [
                format!("?x@@3{}HA", "PEA".repeat(100_000)),
                format!(".?AV?$A@{}H@@@", "PEA".repeat(100_000)),
                format!("?x@@3{}", "??".repeat(100_000)),
            ] {
                Name::from(symbol.as_str()).demangle(DemangleOptions::complete());
            }
            // Each function type repeats the one before it many times over.
            let mut bomb = String::from(".P6AXPEAH");
            bomb.push_str(&"0".repeat(60));
            for reference in 1..9 {
                bomb.push_str("P6AX");
                bomb.push_str(&reference.to_string().repeat(60));
                bomb.push_str("@Z");
            }
            bomb.push_str("@Z");
            assert_eq!(demangle_type_name(&bomb), None);
        })
        .expect("thread spawns");
    worker.join().expect("no panic");
}
