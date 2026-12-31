# Ghidra benchmark scripts

Used for `docs/ghidra_tooling.md`. None of these contain Nintendo data; they run on
the decomp's own build output and on your `orig/PAL10/ipl.bin`-derived `bs2.dol`.

- `truth.py CONFIG_DIR`: ground truth from `config/PAL10/{splits,symbols}.txt` (symbol, size, unit, category). Prints TSV.
- `DumpFuncs.java`: Ghidra post-script; writes functions (`F`), classes (`C`), vtable symbols (`V`) as TSV.
- `BuildFid.java`: post-script; creates a FID db and adds the current program as a library.
- `AttachFid.java`: pre-script; attaches a FID db for analysis.
- `score.py TRUTH.tsv DUMP.tsv...`: counts starts found, names correct/wrong against truth.

Run (Ghidra 12.1.2, GameCube loader for `bs2.dol`; FID library objects via `-loader ElfLoader`):

    analyzeHeadless proj name -import bs2.dol -loader GameCubeLoader -loader-autoloadMaps false \
        -scriptPath . -preScript AttachFid.java DB.fidb -postScript DumpFuncs.java out.tsv
