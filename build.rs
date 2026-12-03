fn main() {
    #[cfg(feature = "swift")]
    {
        // Keep this list aligned with the minimal vendored Swift subset in `vendor/swift`.
        // `CrashReporter.cpp` is intentionally omitted because
        // `SWIFT_RUNTIME_NO_CRASH_REPORTER` disables that implementation path.
        let files = &[
            "src/swiftdemangle.cpp",
            "vendor/swift/lib/Demangling/Context.cpp",
            "vendor/swift/lib/Demangling/Demangler.cpp",
            "vendor/swift/lib/Demangling/ManglingUtils.cpp",
            "vendor/swift/lib/Demangling/NodeDumper.cpp",
            "vendor/swift/lib/Demangling/NodePrinter.cpp",
            "vendor/swift/lib/Demangling/Punycode.cpp",
            "vendor/swift/lib/Demangling/Remangler.cpp",
            "vendor/swift/lib/Demangling/DemanglingErrorHandling.cpp",
        ];

        let mut build = cc::Build::new();
        build
            .cpp(true)
            .std("c++17")
            .files(files)
            .include("vendor/swift/include")
            .define("SWIFT_STDLIB_HAS_TYPE_PRINTING", "1")
            .define("SWIFT_SUPPORTS_CONCURRENCY", "1")
            .define("LLVM_DISABLE_ABI_BREAKING_CHECKS_ENFORCING", "1")
            .define("SWIFT_RUNTIME_NO_CRASH_REPORTER", "1")
            .flag_if_supported("-Wno-unused-parameter")
            .flag_if_supported("-Wno-deprecated-declarations");
        if std::env::var("TARGET")
            .map(|target| target.contains("windows-msvc"))
            .unwrap_or(false)
        {
            // MSVC cannot compile the vendored Swift demangler headers (`llvm`
            // is ambiguous with the vendored `__swift::__runtime::llvm`
            // namespace), so this shim needs clang. Pinning it here keeps the
            // choice local to the shim. Setting CC globally instead leaks into
            // unrelated C build scripts, where it breaks them: the alloca
            // crate compiles with -flto under clang, and MSVC's lib.exe
            // cannot archive the bitcode object (LNK1107).
            #[cfg(windows)]
            {
                println!("cargo:rerun-if-env-changed=VCINSTALLDIR");
                println!("cargo:rerun-if-env-changed=VCToolsInstallDir");
                build.compiler(find_windows_clang());
            }
            #[cfg(not(windows))]
            {
                build.compiler("clang");
            }
        }
        build.compile("swiftdemangle");

        for file in files {
            println!("cargo:rerun-if-changed={}", file);
        }
    }
}

/// Picks the newest Clang available on a Windows host across Visual Studio's
/// bundled LLVM toolset and `PATH`.
///
/// MSVC STL headers enforce a minimum Clang major version (`STL1000` in
/// `yvals_core.h`). On runners and developer machines where Visual Studio is
/// newer than the standalone LLVM on `PATH`, Visual Studio's own bundled
/// `VC\Tools\Llvm` ships a matching Clang while bare `clang` fails the STL
/// version check.
#[cfg(all(feature = "swift", windows))]
fn find_windows_clang() -> std::path::PathBuf {
    use std::path::{Path, PathBuf};
    use std::process::Command;

    let mut llvm_roots: Vec<PathBuf> = Vec::new();
    let mut push_root = |root: PathBuf| {
        if root.is_dir() && !llvm_roots.contains(&root) {
            llvm_roots.push(root);
        }
    };

    if let Ok(vc_install_dir) = std::env::var("VCINSTALLDIR") {
        push_root(PathBuf::from(vc_install_dir).join("Tools").join("Llvm"));
    }
    if let Ok(vc_tools_dir) = std::env::var("VCToolsInstallDir") {
        let path = PathBuf::from(vc_tools_dir);
        if let Some(tools_dir) = path.parent().and_then(Path::parent) {
            push_root(tools_dir.join("Llvm"));
        }
    }

    for env_var in ["ProgramFiles(x86)", "ProgramFiles"] {
        let Ok(program_files) = std::env::var(env_var) else {
            continue;
        };
        let vswhere = PathBuf::from(program_files)
            .join("Microsoft Visual Studio")
            .join("Installer")
            .join("vswhere.exe");
        if !vswhere.is_file() {
            continue;
        }
        if let Ok(output) = Command::new(&vswhere)
            .args([
                "-products",
                "*",
                "-prerelease",
                "-sort",
                "-property",
                "installationPath",
            ])
            .output()
        {
            if output.status.success() {
                for line in String::from_utf8_lossy(&output.stdout).lines() {
                    let trimmed = line.trim();
                    if !trimmed.is_empty() {
                        push_root(PathBuf::from(trimmed).join("VC").join("Tools").join("Llvm"));
                    }
                }
            }
        }
        break;
    }

    let arch_subdirs: &[&str] = if cfg!(target_arch = "aarch64") {
        &["ARM64", "x64", ""]
    } else if cfg!(target_arch = "x86_64") {
        &["x64", ""]
    } else {
        &[""]
    };

    let mut candidates: Vec<PathBuf> = Vec::new();
    for root in &llvm_roots {
        for subdir in arch_subdirs {
            let bin_dir = if subdir.is_empty() {
                root.join("bin")
            } else {
                root.join(subdir).join("bin")
            };
            let clang = bin_dir.join("clang.exe");
            if clang.is_file() {
                candidates.push(clang);
                break;
            }
            let clang_cl = bin_dir.join("clang-cl.exe");
            if clang_cl.is_file() {
                candidates.push(clang_cl);
                break;
            }
        }
    }
    candidates.push(PathBuf::from("clang"));
    candidates.push(PathBuf::from("clang-cl"));

    let mut best: Option<((u32, u32, u32), PathBuf)> = None;
    for candidate in candidates {
        if let Some(version) = probe_clang_version(&candidate) {
            if best.as_ref().map(|(v, _)| version > *v).unwrap_or(true) {
                best = Some((version, candidate));
            }
        }
    }

    best.map(|(_, path)| path)
        .unwrap_or_else(|| PathBuf::from("clang"))
}

#[cfg(all(feature = "swift", windows))]
fn probe_clang_version(path: &std::path::Path) -> Option<(u32, u32, u32)> {
    let output = std::process::Command::new(path)
        .arg("--version")
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    parse_clang_version(&String::from_utf8_lossy(&output.stdout))
        .or_else(|| parse_clang_version(&String::from_utf8_lossy(&output.stderr)))
}

#[cfg(all(feature = "swift", windows))]
fn parse_clang_version(output: &str) -> Option<(u32, u32, u32)> {
    let after = output.split("clang version ").nth(1)?;
    let ver = after.split_whitespace().next()?;
    let mut parts = ver.split('.');
    let parse_num = |s: Option<&str>| -> Option<u32> {
        let digits: String = s?.chars().take_while(|c| c.is_ascii_digit()).collect();
        digits.parse().ok()
    };
    let major = parse_num(parts.next())?;
    let minor = parse_num(parts.next()).unwrap_or(0);
    let patch = parse_num(parts.next()).unwrap_or(0);
    Some((major, minor, patch))
}
