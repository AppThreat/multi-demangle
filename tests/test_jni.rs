//! JNI demangler integration tests. The overload and escape cases that
//! `javac -h` produces are in `tests/corpus/jni_symbols.txt`.
#![cfg(feature = "jni")]

use multi_demangle::{demangle_as, DemangleOptions};
use similar_asserts::assert_eq;

fn jni(symbol: &str) -> Option<String> {
    demangle_as("jni", symbol, DemangleOptions::complete())
}

#[test]
fn test_jni_signatures_and_escapes() {
    for (symbol, expected) in [
        // The example from the JNI specification.
        (
            "Java_p_q_r_A_f__ILjava_lang_String_2",
            "p.q.r.A.f(int, java.lang.String)",
        ),
        ("_Java_p_A_f__", "p.A.f()"),
        (
            "Java_A_f__ZBCSIJFD",
            "A.f(boolean, byte, char, short, int, long, float, double)",
        ),
        (
            "Java_A_f___3Ljava_util_Map_00024Entry_2",
            "A.f(java.util.Map$Entry[])",
        ),
        // A separator followed by an escape is not the signature marker.
        ("Java_p__1A__1f", "p._A._f"),
        ("Java_p_A__0d835_0dcb3", "p.A.𝒳"),
    ] {
        assert_eq!(jni(symbol).as_deref(), Some(expected), "for {symbol}");
    }
}

#[test]
fn test_jni_honors_parameter_option() {
    let symbol = "Java_p_A_f__I";
    for (opts, expected) in [
        (DemangleOptions::complete(), "p.A.f(int)"),
        (DemangleOptions::complete().return_type(false), "p.A.f(int)"),
        (DemangleOptions::complete().parameters(false), "p.A.f"),
        (DemangleOptions::name_only(), "p.A.f"),
    ] {
        assert_eq!(demangle_as("jni", symbol, opts).as_deref(), Some(expected));
    }
}

#[test]
fn test_jni_rejects_malformed_input() {
    for symbol in [
        "",
        "Java_",
        "Java_A",
        "Java_A_",
        "Java__A",
        "Java_p_4A",
        "Java_A_f__Q",
        "Java_A_f__V",
        "Java_A_f__L",
        "Java_A_f__Ljava_lang_String",
        "Java_A_f__L_2",
        "Java_A_f___3",
        "Java_A_f__I__I",
        "Java_A_f_2",
        "Java_A_f_0",
        "Java_A_f_000E9",
        "Java_A_f_00041",
        "Java_A_f_0d835",
        "Java_A_f_0dcb3",
        "Java_A_f_0000a",
        "Java_A_café",
        "Java_A_f@8",
        "JNI_OnLoad",
    ] {
        assert_eq!(jni(symbol), None, "for {symbol}");
    }
    // A malformed signature rejects the symbol even when it is not printed.
    assert_eq!(
        demangle_as("jni", "Java_A_f__Q", DemangleOptions::name_only()),
        None
    );
    // More array dimensions than the class file format allows.
    assert_eq!(jni(&format!("Java_A_f__{}I", "_3".repeat(256))), None);
    assert_eq!(jni(&format!("Java_A_{}", "a".repeat(100_000))), None);
}
