# Ghidra tooling survey and benchmark

Survey of community Ghidra tools for the BS2 decomp, benchmarked on our `bs2.dol`
(PAL 1.0, PowerPC Gekko, CodeWarrior GC/1.2.5n, byte-matching target). All numbers
below were measured in this session; anything not run is marked.

## Recommendation

- **Function ID (built-in FID), with a library built from our own matched objects:** the one tool that measurably names code. Keep it as a tool for future work. It does not replace the decomp, and the number below is an upper bound (see caveat).
- **Standard recipe:** unchanged. Nothing here clearly beats the current recipe on a new, unseen binary, so no edit to `docs/sdk_libs.md`.
- **Not benchmarked, recommend skipping for now:** BinDiff/BinExport (needs a second build of the target, which we don't have), C++ Class Analyzer and OOAnalyzer/Kaiju (the target has no classes or vtables; see the C++ check), Ghidrathon (scripting only).

## Setup (measured)

- Ghidra **12.1.2** (not 11.x). Downloaded from SourceForge mirror, SHA-256 `b62e81a0390618466c019c60d8c2f796ced2509c4c1aea4a37644a77272cf99d`.
- GameCube loader: `Cuyler36/Ghidra-GameCube-Loader` @ `78f0a72` (2026-12-17), built with Gradle against 12.1.2. Its `CodeWarriorDemangler` and `GCAnalyzer` run but the CodeWarrior demangle task throws NPE on this build (about 180 log errors, no effect on names we checked).
- Ghidra 11.x not tested (see the support table below).
- JDK 21 (Ghidra 12.1.2 needs 21+).
- Target: `bs2.dol` from `orig/PAL10/ipl.bin`, hash `b8c584d9…` (matches `config/PAL10/build.sha1`).
- Ground truth: 2039 function symbols from `config/PAL10/symbols.txt`, sorted into SDK (665), JAudio (678), game (696).

## Results

| Run | Functions found | Starts match truth | Named | Named correct | Named wrong | Time |
|---|---|---|---|---|---|---|
| Baseline (GameCube loader, no FID) | 1950 | 1938 / 2039 | 0 | 0 | 0 | 16 s analysis (21 s headless wall) |
| + FID (SDK + JAudio library, 155 objects) | 1950 | 1938 / 2039 | 925 | 905 | 20 | 0.7 s FID analyzer, 23 s wall |

Per category, named-and-correct: SDK 425 / 665, JAudio 480 / 678, game 0 / 696. Signatures
recovered by FID: 23 (1950 functions in total). Classes: 0. Vtable symbols: 0.

FID library build: 155 objects from `build/PAL10/src/{dolphin,jaudio,MSL_C,Runtime,TRK}`,
imported with `ElfLoader`, analyzed, added per program. Took 74 s. Some objects produced
zero entries until analysis was on (`-noanalysis` excludes everything).

Wrong names (20) are FID conflicts, e.g. `DVDLowRequestError` on `DVDLowStopMotor`,
`BlockWriteCallback` on `BlockReadCallback`. Conflicts show up where two library functions hash the same.

## Caveat (important)

The FID library here is our own matched build of the same source, so every SDK and JAudio
hit is a self-match. 905 correct is an upper bound, not evidence that FID identifies
third-party code in a new binary. To test that, we need a library built from a different
version of a library than the one in the target. Not run yet.

## Survey: license and Ghidra version support

"Documented" means the tool's own README, build file or CI says it supports that Ghidra
version. "Tested" means we ran it here. Only Ghidra 12.1.2 was tested, and only FID and
the GameCube loader ran; everything else below is documented only. License and last commit
were read from a shallow clone of each repo on 2026-12-31.

| Tool | License (repo) | Last commit | Ghidra support, documented | Tested here |
|---|---|---|---|---|
| Built-in FID (Ghidra) | Apache 2.0 (Ghidra) | Ghidra 12.1.2 | 12.1.2 | yes, 12.1.2 |
| GameCube loader (Cuyler36) | Apache 2.0 | 2026-12-17 | built against 12.1.2 | yes, 12.1.2 |
| BinExport (google) | Apache 2.0 | 2026-12-04 | Ghidra 11.0.3 (`java/README.md`) | no |
| BinDiff (google) | Apache 2.0 | 2026-12-16 | lists Ghidra via BinExport (`docs/disassemblers.md`); version column not verified | no |
| Ghidra C++ Class Analyzer (astrelsky) | MIT | 2023-10-01 | CI tests Ghidra 10.2 only (`.github/workflows/test.yml`) | no |
| CERT Kaiju (CERTCC) | BSD (SEI) | 2026-10-23 | Ghidra 10.3.x through 12.2.x (`README.md`; JDK 25 for 12.2) | no |
| OOAnalyzer (CERT Pharos) | BSD (SEI) | 2026-10-20 | IDA-based analyzer; Ghidra side is the Kaiju JSON importer | no |
| Ghidrathon (mandiant) | Apache 2.0 | 2024-05-08 | Ghidra >= 10.3.2; CI builds 10.3.2 and 11.0 | no |
| objdiff (encounter) | MIT or Apache 2.0 (dual) | 2026-10-19 | not a Ghidra tool; `objdiff-cli` v3.8.3 is already used by `build/tools/objdiff-cli` | in use, not benchmarked |
| decomp.me (decompme) | MIT | 2026-12-21 | not a Ghidra tool; web app, self-host via Docker | no |

Notes:

- Earlier draft said decomp.me is AGPL. Its README says MIT. Corrected.
- OOAnalyzer itself needs IDA (`tools/ooanalyzer/ida`). Kaiju only imports its output into Ghidra. Whether that path works on PowerPC is unknown.
- Ghidra 11.x: documented for BinExport (11.0.3), Kaiju (11.0-11.4) and Ghidrathon (11.0). Not tested by us. The C++ Class Analyzer documents only 10.2.

## C++ check on BS2 / JAudio

Earlier draft said "BS2 is C, no classes". That was too broad. Measured on `config/PAL10/symbols.txt`
(2039 function symbols, of which 835 contain `__`):

- 599 are CodeWarrior C++-style mangled free or static functions (e.g. `Nas_SubSeq__FP4sub`, `__24ReadOfs__FP5seqp_Ul`). The `F` argument form does not mean a class method.
- 1 is a namespace-qualified MSL math function (`sqrtf__3stdFf`).
- 0 are class-method names of the form `Class__<len>NameF...`.
- 0 vtable, typeinfo or RTTI symbols (`__vt`, `_vtbl`, `__ti`, `RTTI`).
- 1 `__ct`/`__dt` match, which is `__ctype_map` (a data table, not a constructor).

So the target uses C++ name mangling but has no recovered classes or vtables to find.
Class Analyzer and OOAnalyzer/Kaiju have nothing to measure here. They are only useful for a
future target with real C++ classes.

## Tools not benchmarked

- **BinDiff + BinExport:** needs two binaries of the same program (different versions). We only have PAL 1.0. Not run.
- **Ghidra C++ Class Analyzer / CERT OOAnalyzer (via Kaiju):** no classes or vtables in the target (see C++ check). Not run.
- **Ghidrathon:** Python 3 scripting, not a recovery tool. Not run.
- **decomp.me:** web service. Self-host not set up. Not run.
- **objdiff:** already used here (`build/tools/objdiff-cli`); it is the diff tool in the decomp build. Not compared.

## Reproduce

Scripts in `decomp/tools/ghidra-bench/` (see its README). They read only our build
output and `bs2.dol`; no Nintendo binaries are committed.
