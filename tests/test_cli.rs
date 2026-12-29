//! Integration tests driving the `multi-demangle` binary end to end:
//! argument mode, stdin filter mode over `nm` fixtures, the `--normalize`
//! hygiene passes, structured JSON output, and the informational flags.

#![cfg(feature = "cli")]

use std::io::Write;
use std::process::{Command, Stdio};

const BIN: &str = env!("CARGO_BIN_EXE_multi-demangle");

struct Output {
    stdout: String,
    status: i32,
}

fn run_bytes(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(BIN)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("binary spawns");
    // Stdin is written from a thread so the parent can drain stdout while
    // the child is still reading; large inputs would otherwise deadlock on
    // the pipe buffers.
    let mut pipe = child.stdin.take().expect("stdin piped");
    let input = stdin.to_vec();
    let writer = std::thread::spawn(move || {
        pipe.write_all(&input).expect("stdin write");
    });
    let output = child.wait_with_output().expect("wait");
    writer.join().expect("stdin writer");
    Output {
        stdout: String::from_utf8(output.stdout).expect("stdout utf-8"),
        status: output.status.code().expect("exit code"),
    }
}

fn run(args: &[&str], stdin: Option<&str>) -> Output {
    run_bytes(args, stdin.map(str::as_bytes).unwrap_or(b""))
}

#[test]
fn arg_mode_demangles_each_argument() {
    let out = run(&["_ZN3foo3barEv", "libc.so.6", "_Z1hic"], None);
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "foo::bar()\nlibc.so.6\nh(int, char)\n");
}

#[test]
#[cfg(all(feature = "cpp", feature = "msvc"))]
fn types_flag() {
    let out = run(
        &["--types", "N3foo3barE", "*3Foo", ".PEAVFoo@@", "3Foox"],
        None,
    );
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "foo::bar\nFoo\nclass Foo *\n3Foox\n");

    // A line of stdin is decoded only as a whole, so words in prose stay.
    let out = run(&["--types"], Some("  PKc\n.?AUFoo@@\r\ni am here\n"));
    assert_eq!(out.stdout, "  char const*\nstruct Foo\r\ni am here\n");

    let out = run(&["--types", "--structured", "i"], None);
    assert_ne!(out.status, 0);
}

#[test]
fn name_only_flag() {
    let out = run(&["-n", "_Z1hic"], None);
    assert_eq!(out.stdout, "h\n");
}

#[test]
fn scala_native_output_flags() {
    let symbol = "_SM17java.lang.IntegerD7compareiiiEo";
    let out = run(&[symbol], None);
    assert_eq!(out.stdout, "java.lang.Integer.compare(Int,Int): Int\n");
    let out = run(&["--no-return-type", symbol], None);
    assert_eq!(out.stdout, "java.lang.Integer.compare(Int,Int)\n");
    let out = run(&["-n", symbol], None);
    assert_eq!(out.stdout, "java.lang.Integer.compare\n");
}

#[test]
fn forced_language() {
    let out = run(
        &["-l", "scala-native", "_SM17java.lang.IntegerD7compareiiiEo"],
        None,
    );
    assert_eq!(out.stdout, "java.lang.Integer.compare(Int,Int): Int\n");

    // Forcing a language the symbol does not use passes it through verbatim.
    let out = run(&["-l", "swift", "_ZN3foo3barEv"], None);
    assert_eq!(out.stdout, "_ZN3foo3barEv\n");
}

#[test]
fn filter_mode_nm_fixture() {
    let input = include_str!("fixtures/nm_dump.txt");
    let expected = include_str!("fixtures/nm_demangled.txt");
    let out = run(&[], Some(input));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, expected);
}

#[test]
fn filter_mode_normalize_fixture() {
    let input = include_str!("fixtures/nm_hygiene_dump.txt");
    let expected = include_str!("fixtures/nm_hygiene_demangled.txt");
    let out = run(&["--normalize"], Some(input));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, expected);
}

#[test]
fn filter_mode_preserves_whitespace() {
    let out = run(&[], Some("a  _ZN3foo3barEv\tb\n"));
    assert_eq!(out.stdout, "a  foo::bar()\tb\n");
}

#[test]
fn filter_mode_replaces_invalid_utf8() {
    let out = run_bytes(&[], b"_ZN3foo3barEv \xff\xfe text\n");
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "foo::bar() \u{FFFD}\u{FFFD} text\n");
}

#[test]
fn empty_stdin() {
    let out = run(&[], Some(""));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "");
}

#[test]
fn normalize_argument_mode() {
    let out = run(
        &[
            "--normalize",
            "memcpy@plt",
            "__imp_CreateFileW",
            "_Z1hic@GLIBC_2.2.5",
            "bar.llvm.12345",
        ],
        None,
    );
    assert_eq!(out.status, 0);
    // The version-stripped C++ symbol is demangled after cleanup.
    assert_eq!(out.stdout, "memcpy\nCreateFileW\nh(int, char)\nbar\n");

    // Without --normalize the decorated symbols pass through.
    let out = run(&["memcpy@plt", "_Z1hic@GLIBC_2.2.5"], None);
    assert_eq!(out.stdout, "memcpy@plt\n_Z1hic@GLIBC_2.2.5\n");
}

#[test]
fn normalize_filter_mode_cleans_unmangled_tokens() {
    // `.llvm.` clone suffixes and legacy Rust `$`-escapes classify as
    // unmangled, so the candidate gate must not hide them from --normalize.
    let out = run(&["--normalize"], Some("bar.llvm.12345 foo$LT$\n"));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "bar foo<\n");

    // Without --normalize they pass through untouched.
    let out = run(&[], Some("bar.llvm.12345 foo$LT$\n"));
    assert_eq!(out.stdout, "bar.llvm.12345 foo$LT$\n");
}

#[test]
fn normalize_structured_filter_mode_records_cleaned_tokens() {
    // The address and the nm type letter are unmangled and unchanged, so
    // they stay out of the output; the cleaned token is reported.
    let out = run(&["-s", "--normalize"], Some("0000 T bar.llvm.12345\n"));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout.lines().count(), 1, "{}", out.stdout);
    assert!(
        out.stdout.contains(r#""mangled":"bar.llvm.12345""#),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(r#""demangled":"bar""#),
        "{}",
        out.stdout
    );
}

#[test]
fn objc_selector_argument() {
    // Hyphen-prefixed selectors are accepted as values, not flags.
    let out = run(&["-[Foo bar:blub:]"], None);
    assert_eq!(out.status, 0);
    // Selectors are already readable and pass through unchanged.
    assert_eq!(out.stdout, "-[Foo bar:blub:]\n");

    // Structured mode classifies them as mangled ObjC.
    let out = run(&["-s", "-[Foo bar:blub:]"], None);
    assert_eq!(out.status, 0);
    assert!(
        out.stdout.contains(r#""status":"mangled""#),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(r#""language":"objc""#),
        "{}",
        out.stdout
    );
}

#[test]
fn structured_argument_mode() {
    let out = run(&["-s", "_ZN3foo3barEv"], None);
    assert_eq!(out.status, 0);
    assert!(
        out.stdout.contains(r#""mangled":"_ZN3foo3barEv""#),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(r#""demangled":"foo::bar()""#),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(r#""status":"mangled""#),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains(r#""language":"cpp""#), "{}", out.stdout);
    assert!(out.stdout.contains(r#""decorations":[]"#), "{}", out.stdout);
}

#[test]
fn structured_argument_mode_reports_decorations() {
    let out = run(&["-s", "_Z1hic@GLIBC_2.2.5"], None);
    assert!(
        out.stdout
            .contains(r#""kind":"version","value":"GLIBC_2.2.5""#),
        "{}",
        out.stdout
    );
}

#[test]
fn structured_filter_mode_skips_plain_tokens() {
    let input = "0000000000400528 T _ZN3foo3barEv\nplain words here\n";
    let out = run(&["-s"], Some(input));
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout.lines().count(), 1, "{}", out.stdout);
    assert!(
        out.stdout.contains(r#""mangled":"_ZN3foo3barEv""#),
        "{}",
        out.stdout
    );
}

#[test]
fn structured_output_is_never_colorized() {
    let out = run(&["-s", "--color=always", "_ZN3foo3barEv"], None);
    assert_eq!(out.status, 0);
    assert!(!out.stdout.contains('\x1b'), "{}", out.stdout);
}

#[test]
fn list_languages_prints_languages() {
    let out = run(&["--list-languages"], None);
    assert_eq!(out.status, 0);
    for language in [
        "cpp",
        "rust",
        "swift",
        "objc",
        "objcpp",
        "scala-native",
        "d",
        "fortran",
        "kotlin-native",
        "ada",
        "nim",
        "ocaml",
        "haskell",
        "jni",
    ] {
        assert!(
            out.stdout.contains(language),
            "missing {language}: {}",
            out.stdout
        );
    }
}

#[test]
fn new_language_backends_demangle() {
    for (symbol, expected) in [
        ("_D6module4funcFZv", "module.func()"),
        (
            "_kfun:com.example.Foo.bar(kotlin.String;kotlin.Int)",
            "com.example.Foo.bar(String, Int)",
        ),
        // ObjC runtime metadata passes through unchanged.
        ("_OBJC_CLASS_$_Foo", "_OBJC_CLASS_$_Foo"),
    ] {
        let out = run(&[symbol], None);
        assert_eq!(out.status, 0, "for {symbol}");
        assert_eq!(out.stdout, format!("{expected}\n"), "for {symbol}");
    }
}

#[test]
fn ada_and_fortran_need_an_explicit_language() {
    // Both manglings are flat identifier shapes that fit ordinary C symbols
    // just as well, so auto-detection passes them through untouched...
    for symbol in [
        "ada__exceptions__last_chance_handlerXn",
        "__my_module_MOD_my_proc",
        "toHex__pureZstrutils_u2107",
        "camlStdlib__List.map_270",
        "base_GHCziBase_map_info",
        "Java_com_example_Native_1Lib_plain",
    ] {
        let out = run(&[symbol], None);
        assert_eq!(out.stdout, format!("{symbol}\n"), "for {symbol}");
    }
    // ...and `--language` is what reaches the backend.
    for (language, symbol, expected) in [
        (
            "ada",
            "ada__exceptions__last_chance_handlerXn",
            "ada.exceptions.last_chance_handler",
        ),
        ("fortran", "__my_module_MOD_my_proc", "my_module::my_proc"),
        ("nim", "toHex__pureZstrutils_u2107", "pure/strutils.toHex"),
        ("ocaml", "camlStdlib__List.map_270", "Stdlib.List.map"),
        ("haskell", "base_GHCziBase_map_info", "base:GHC.Base.map"),
        (
            "jni",
            "Java_p_q_r_A_f__ILjava_lang_String_2",
            "p.q.r.A.f(int, java.lang.String)",
        ),
    ] {
        let out = run(&["--language", language, symbol], None);
        assert_eq!(out.status, 0, "for {symbol}");
        assert_eq!(out.stdout, format!("{expected}\n"), "for {symbol}");
    }
}

#[test]
fn forced_fortran_demangles_the_plain_g77_form() {
    // Auto-detection passes `init_` through...
    let out = run(&["init_"], None);
    assert_eq!(out.stdout, "init_\n");
    // ...but the forced backend demangles it.
    let out = run(&["-l", "fortran", "init_"], None);
    assert_eq!(out.stdout, "init\n");
    let out = run(&["--language", "fortran", "my_sub__"], None);
    assert_eq!(out.stdout, "my_sub\n");
}

#[test]
fn structured_output_for_new_backends() {
    let out = run(&["-s", "_D6module4Test6methodMFiZi"], None);
    assert_eq!(out.status, 0);
    assert!(out.stdout.contains("\"language\":\"d\""), "{}", out.stdout);
    assert!(out.stdout.contains("\"kind\":\"method\""), "{}", out.stdout);

    let out = run(&["-s", "_OBJC_CLASS_$_Foo"], None);
    assert!(
        out.stdout.contains("\"kind\":\"objc_class\""),
        "{}",
        out.stdout
    );
}

#[test]
fn version_includes_backends() {
    let out = run(&["--version"], None);
    assert_eq!(out.status, 0);
    assert!(
        out.stdout.contains(env!("CARGO_PKG_VERSION")),
        "{}",
        out.stdout
    );
    assert!(out.stdout.contains("enabled backends:"), "{}", out.stdout);
}

#[test]
fn color_flag() {
    let out = run(&["--color=always", "_ZN3foo3barEv"], None);
    assert_eq!(out.stdout, "\x1b[1mfoo::bar()\x1b[0m\n");
    let out = run(&["--color=never", "_ZN3foo3barEv"], None);
    assert_eq!(out.stdout, "foo::bar()\n");
    // Unmangled output is never colorized.
    let out = run(&["--color=always", "libc.so.6"], None);
    assert_eq!(out.stdout, "libc.so.6\n");
}

#[test]
fn swift_symbol_with_dollar_argument() {
    // `$` in argv stresses console quoting on the Windows CI runners.
    let out = run(&["$s8mangling6curry1yyF"], None);
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "mangling.curry1() -> ()\n");
}

#[test]
fn corpus_filter_mode_preserves_lines() {
    for corpus in [
        "tests/corpus/cpp_symbols.txt",
        "tests/corpus/rust_symbols.txt",
        "tests/corpus/swift_symbols.txt",
    ] {
        let input = std::fs::read_to_string(corpus).expect("corpus file exists");
        let out = run(&[], Some(&input));
        assert_eq!(out.status, 0, "{corpus}");
        assert_eq!(
            out.stdout.lines().count(),
            input.lines().count(),
            "{corpus}"
        );
    }
}

#[test]
fn corpus_cpp_symbol_demangles_via_cli() {
    let input = std::fs::read_to_string("tests/corpus/cpp_symbols.txt").unwrap();
    let first = input.lines().next().unwrap();
    let out = run(&[first], None);
    assert_eq!(out.status, 0);
    assert!(
        out.stdout.contains("DIEVisitor::visitDIERef"),
        "unexpected: {}",
        out.stdout
    );
}

#[test]
fn canonical_flag_prints_canonical_names() {
    let out = run(
        &[
            "--canonical",
            "_ZN3std2io4Read11read_to_end17hb85a0f6802e14499E",
            "_Z1hic@GLIBC_2.2.5",
            "libc.so.6",
        ],
        None,
    );
    assert_eq!(out.status, 0);
    assert_eq!(out.stdout, "std::io::Read::read_to_end\nh\nlibc.so.6\n");

    let out = run(&["--canonical"], Some("0001 T _ZN3foo3barEv\n"));
    assert_eq!(out.stdout, "0001 T foo::bar\n");

    let out = run(&["--canonical", "--structured", "x"], None);
    assert_ne!(out.status, 0);
}
