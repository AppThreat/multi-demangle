//! Haskell (GHC) demangler integration tests. The inputs here that are not in
//! `tests/corpus/haskell_symbols.txt` are composed from the encoding rules.
#![cfg(feature = "haskell")]

use multi_demangle::{demangle_as, DemangleOptions};
use similar_asserts::assert_eq;

fn haskell(symbol: &str) -> Option<String> {
    demangle_as("haskell", symbol, DemangleOptions::complete())
}

#[test]
fn test_haskell_names_and_suffixes() {
    for (symbol, expected) in [
        ("base_GHCziBase_map_closure", "base:GHC.Base.map"),
        ("_base_GHCziBase_map_entry", "base:GHC.Base.map"),
        ("Main_main_info", "Main.main"),
        ("ZCMain_main_closure", ":Main.main"),
        // A function called `con` and the `con_info` suffix.
        ("Main_con_info", "Main.con"),
        ("base_Foo_con_info", "base:Foo.con"),
        ("base_Foo_Bar_con_info", "base:Foo.Bar"),
        ("Main_Z0T_closure", "Main.()"),
        ("Main_Z3H_con_info", "Main.(#,,#)"),
        ("Main_Z0H_con_info", "Main.(##)"),
        ("Main_fz27U_info", "Main.f'"),
        ("Main_z3bbU_info", "Main.λ"),
        ("Main_zz_ZZ_info", ""),
        ("Main_zzZZ_info", "Main.zZ"),
    ] {
        let expected = (!expected.is_empty()).then(|| expected.to_string());
        assert_eq!(haskell(symbol), expected, "for {symbol}");
    }
}

#[test]
fn test_haskell_rejects_malformed_input() {
    for symbol in [
        "",
        "_",
        "_info",
        "map_info",
        "Main_main",
        "Main_main_fast",
        "stg_upd_frame_info",
        "stg_ap_p_fast",
        "base_ghc_map_info",
        "Main__info",
        "Main_z_info",
        "Main_Z_info",
        "Main_zk_info",
        "Main_Z1T_info",
        "Main_Z65T_info",
        "Main_Z99999999999999999999T_info",
        "Main_Z3_info",
        "Main_zaU_Z_info",
        "Main_z12_info",
        "Main_z110000U_info",
        "Main_z0d800U_info",
        "Main_z0ffffffffffffU_info",
        "Main_z0aU_info",
        "Main_é_info",
        "a_b_c_d_info",
    ] {
        assert_eq!(haskell(symbol), None, "for {symbol}");
    }
    assert_eq!(haskell(&format!("Main_{}_info", "a".repeat(100_000))), None);
    // The largest expansion stays proportional to the input.
    let symbol = format!("Main_{}_info", "Z64T".repeat(4000));
    let demangled = haskell(&symbol).expect("tuples decode");
    assert!(demangled.len() <= symbol.len() * 17);
}
