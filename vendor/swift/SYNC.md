# Swift vendor sync log

Records of every `vendor/swift` sync from upstream Swift, produced by
`scripts/sync-swift.sh <swift-tag>` (run it rather than editing by hand).
Each entry lists the upstream refs, what changed in the vendored subset,
the diffstat, and the validation results. The `sync-metadata` block at the
bottom always describes the most recent sync; the monthly CI reminder
workflow parses it to list upstream commits since the last sync.

## 2026-08-29 — swift-6.3.3-RELEASE

- Swift ref: swift-6.3.3-RELEASE (064859e41d68596f486c5d724401cb370f260409)
- LLVM ref: swift-6.3.3-RELEASE (82cdc19fa54d566969527b56f587ea8ea30bef51)
- Headers added to the manifest: none
- Manifest files missing upstream: none
- Diffstat:  18 files changed, 3023 insertions(+), 1481 deletions(-)
- New files:
  vendor/swift/SYNC.md
  vendor/swift/include/llvm-c/
  vendor/swift/include/llvm/ADT/ADL.h
  vendor/swift/include/llvm/ADT/DenseMapInfo.h
  vendor/swift/include/llvm/ADT/STLForwardCompat.h
  vendor/swift/include/llvm/ADT/STLFunctionalExtras.h
  vendor/swift/include/llvm/ADT/bit.h
  vendor/swift/include/llvm/Config/
  vendor/swift/include/llvm/Support/DataTypes.h
- Validation: cargo test --all-features PASS; pytest PASS; ASan/UBSan corpus PASS


## 2026-09-15 — swift-6.4.0-RELEASE

- Swift ref: swift-6.4.0-RELEASE (b8189d766d86ad7fc8106787d6ce9e402f38dd72)
- LLVM ref: swift-6.4.0-RELEASE (903b9faaae5c43ecc9b7e33f8db9c94c7429374a)
- Headers added to the manifest: none
- Manifest files missing upstream: lib/Demangling/Errors.cpp — renamed upstream
  to lib/Demangling/DemanglingErrorHandling.cpp (byte-identical modulo the
  header comment); vendored under the new name, dropped the old one, and
  updated build.rs/scripts accordingly
- Diffstat:  10 files changed, 137 insertions(+), 26 deletions(-)
- Mangling changes: Read2Accessor/Modify2Accessor renamed to
  YieldingBorrowAccessor/YieldingMutateAccessor (printed `yielding_borrow`/
  `yielding_mutate`, SE-0474); new BuiltinBorrow node (`BW`, SE-0507);
  new ImplNonisolatedNonsendingIsolation impl-function-type flag (`N`,
  printed `@caller_isolated`); new EscapingClosureProp function-signature
  specialization parameter (`E`); inverse requirements on associated types
  (`j`/`J`)
- New files:
  vendor/swift/lib/Demangling/DemanglingErrorHandling.cpp
- Validation: cargo test --all-features PASS; pytest PASS (run after the
  sync — the script skipped it because the venv lacked maturin at the time);
  ASan/UBSan corpus PASS (including the new tests/corpus/swift/6.4.0 corpus);
  added per-toolchain corpus tests/corpus/swift/6.4.0 (Apple Swift 6.4.0,
  arm64-apple-macosx, with -enable-experimental-feature CoroutineAccessors
  for the fixture's SE-0474 accessors)


## 2026-10-01 — swift-6.4.0-RELEASE

- Swift ref: swift-6.4.0-RELEASE (b8189d766d86ad7fc8106787d6ce9e402f38dd72)
- LLVM ref: swift-6.4.0-RELEASE (903b9faaae5c43ecc9b7e33f8db9c94c7429374a)
- Headers added to the manifest: none
- Manifest files missing upstream: none
- Diffstat: no changes
- Note: the upstream `main` commits since 2026-09-15 that touch the
  demangling sources (41f0d2d "[NFC] Remove unused includes", e67b665 merge)
  are not reachable from any `swift-*-RELEASE` tag yet, so the vendored
  subset is unchanged; they will land with the next release-tag sync
- Validation: cargo test --all-features PASS; pytest PASS; ASan/UBSan corpus PASS


## 2026-11-01 — swift-6.4.2-RELEASE

- Swift ref: swift-6.4.2-RELEASE (83eb12448e4323abbf81b0153dced2faff02d22f)
- LLVM ref: swift-6.4.2-RELEASE (fb5f84d903a3b4e7aea15cd5666598a46f56c833)
- Headers added to the manifest: none
- Manifest files missing upstream: none
- Diffstat: no changes
- Note: the commit the reminder flagged (059bc02, the merge of upstream
  PR #90130) touches `lib/IRGen/GenReflection.cpp` only, which the vendored
  subset does not compile, and adds no demangling changes on top of main;
  it is not reachable from any `swift-*-RELEASE` tag either. No commit
  between the swift-6.4.0-RELEASE and swift-6.4.2-RELEASE tags touched
  `lib/Demangling` or `include/swift/Demangling`, so the vendored files and
  the corpus snapshots are unchanged. Demangling work currently on main
  (owned callee conventions in TypeDecoder, the `@called(...)` to `@once`
  rename, retroactive-conformance mangling) will arrive with the next
  release-tag sync
- Validation: cargo test --all-features PASS; pytest PASS; ASan/UBSan corpus PASS


## 2026-12-02 — swift-6.4.3-RELEASE

- Swift ref: swift-6.4.3-RELEASE (51bb1b87378c36f0b1dc9cfbb5491d6bb4af3ac2)
- LLVM ref: swift-6.4.3-RELEASE (fb5f84d903a3b4e7aea15cd5666598a46f56c833)
- Headers added to the manifest: none
- Manifest files missing upstream: none
- Diffstat:  4 files changed, 17 insertions(+), 1 deletion(-)
- Mangling changes: the 6.4.3 demangler backport of upstream PR #93535
  (c55919111a9, "[6.4.3][IRGen] Emit mangled name ref into TEXT") is the one
  commit between the tags. The demangler now parses the lowercase `Md`
  suffix (demangling cache variable for type metadata, the form the Swift
  runtime actually emits; only uppercase `MD` was recognized before) and the
  new `MR` suffix (mangled name ref for type metadata, new node kind
  TypeMetadataMangledNameRef); the remangler now emits `Md` for demangling
  cache variables (it previously emitted the invalid `MD`) and `MR` for the
  new node. Symbols using these suffixes previously fell through unhandled
  and were echoed back unchanged; the 6.3.3 corpus snapshot was regenerated
  for the 22 such symbols (11 `Md`/`MR` pairs), which now demangle. The
  6.4.0 corpus fixture contains no `Md`/`MR` symbols, so its snapshot is
  unchanged
- Validation: cargo test --all-features PASS (after the reviewed corpus
  snapshot update); pytest PASS; ASan/UBSan corpus PASS

<!-- sync-metadata
swift-ref: swift-6.4.3-RELEASE
swift-commit: 51bb1b87378c36f0b1dc9cfbb5491d6bb4af3ac2
llvm-ref: swift-6.4.3-RELEASE
llvm-commit: fb5f84d903a3b4e7aea15cd5666598a46f56c833
date: 2026-12-02
-->
