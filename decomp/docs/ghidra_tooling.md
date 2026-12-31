# Ghidra tooling survey and benchmark

Survey of community Ghidra tools for the BS2 decomp, benchmarked on our `bs2.dol`
(PAL 1.0, PowerPC Gekko, CodeWarrior GC/1.2.5n, byte-matching target). All numbers
below were measured in this session; anything not run is marked.

## Recommendation

- **Function ID (built-in FID), with a library built from our own matched objects:** the one tool that measurably names code. Keep it as a tool for future work. It does not replace the decomp, and the number below is an upper bound (see caveat).
- **Standard recipe:** unchanged. Nothing here clearly beats the current recipe on a new, unseen binary, so no edit to `docs/sdk_libs.md`.
- **Not benchmarked, recommend skipping for now:** BinDiff/BinExport (needs a second build of the target, which we don't have), C++ Class Analyzer and OOAnalyzer (BS2 is C; no classes or vtables to recover), Ghidrathon (scripting only).

## Setup (measured)

- Ghidra **12.1.2** (not 11.x). Downloaded from SourceForge mirror, SHA-256 `b62e81a0390618466c019c60d8c2f796ced2509c4c1aea4a37644a77272cf99d`.
- GameCube loader: `Cuyler36/Ghidra-GameCube-Loader` @ `78f0a72` (2026-12-17), built with Gradle against 12.1.2. Its `CodeWarriorDemangler` and `GCAnalyzer` run but the CodeWarrior demangle task throws NPE on this build (about 180 log errors, no effect on names we checked).
- Ghidra 11.x not tested.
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

## Tools not benchmarked

- **BinDiff + BinExport:** needs two binaries of the same program (different versions). We only have PAL 1.0. Not run.
- **Ghidra C++ Class Analyzer / CERT OOAnalyzer:** BS2 is C, no classes or vtables to recover, so nothing to measure. Not run.
- **Ghidrathon:** Python 3 scripting, not a recovery tool. Not run.
- **decomp.me:** web service (AGPL-3.0 source). Self-host not set up. Not run.
- **objdiff:** already used here (`build/tools/objdiff-cli`); it is the diff tool in the decomp build. Not compared.

Licenses for BinDiff/BinExport, Class Analyzer, OOAnalyzer, Ghidrathon and objdiff were
not verified in this session. Check each repo's LICENSE before reusing code from it.

## Reproduce

Scripts in `decomp/tools/ghidra-bench/` (see its README). They read only our build
output and `bs2.dol`; no Nintendo binaries are committed.
