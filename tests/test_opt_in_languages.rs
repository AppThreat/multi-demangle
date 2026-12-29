//! The opt-in backends added alongside Ada and Fortran must never be reached
//! by auto-detection, and no input may make them panic.

use multi_demangle::{
    classify_symbol, demangle_as, detect_language, Demangle, DemangleOptions, SymbolStatus,
};
use symbolic_common::Name;

fn corpus(lang: &str) -> Vec<String> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/corpus")
        .join(format!("{lang}_symbols.txt"));
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{} is readable: {e}", path.display()))
        .lines()
        .map(str::to_string)
        .collect()
}

// `looks_mangled` is not checked here: it is a shape test for the GNU v2
// `name__<qualifier>` join, which some Nim, OCaml and JNI names happen to have.
#[test]
fn test_auto_detection_never_claims_opt_in_symbols() {
    for lang in ["nim", "ocaml", "haskell", "jni"] {
        for symbol in corpus(lang) {
            assert_eq!(detect_language(&symbol), None, "{symbol}");
            assert_eq!(
                classify_symbol(&symbol),
                SymbolStatus::Unmangled,
                "{symbol}"
            );
            assert_eq!(
                Name::from(symbol.as_str()).demangle(DemangleOptions::complete()),
                None,
                "{symbol}"
            );
        }
    }
}

#[test]
fn test_truncated_and_non_ascii_input_never_panics() {
    for lang in ["nim", "ocaml", "haskell", "jni"] {
        for symbol in corpus(lang) {
            let boundaries: Vec<usize> = (0..=symbol.len())
                .filter(|&i| symbol.is_char_boundary(i))
                .collect();
            for &cut in &boundaries {
                for mutated in [
                    symbol[..cut].to_string(),
                    symbol[cut..].to_string(),
                    format!("{}é{}", &symbol[..cut], &symbol[cut..]),
                    format!("{}_0{}", &symbol[..cut], &symbol[cut..]),
                    format!("{}${}", &symbol[..cut], &symbol[cut..]),
                ] {
                    for claimant in ["nim", "ocaml", "haskell", "jni"] {
                        let _ = demangle_as(claimant, &mutated, DemangleOptions::complete());
                    }
                }
            }
        }
    }
}
