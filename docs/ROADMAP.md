# Roadmap

The goal: power on any x86-64 PC and have it feel like a GameCube booting, with
a menu that can boot an OS and change real BIOS settings.

## Approach

GameCoob is a **UEFI application**, not replacement firmware. The motherboard's
firmware initializes the hardware, then hands off to us before any OS loads.
From there we have the framebuffer (GOP), keyboard and controller input, disk
access, and the firmware's settings data. Nothing is flashed, so a bug can't
brick a board, and the whole thing is developed and tested in QEMU with OVMF.

Everything built this way (renderer, menus, settings parsing) carries over to
the optional firmware-level version in phase 6.

Language: Rust with the [`uefi`](https://crates.io/crates/uefi) crate, `no_std`.

## Phase 1: Prototype (done)

- [x] Rust UEFI app that builds to `BOOTX64.EFI` and boots in QEMU/OVMF
- [x] Frame-rate-independent animation (TSC timer calibrated against `Stall`)
- [x] Prototype cube intro and text menu (Boot, Settings, Firmware Setup,
      Restart, Power Off); since removed in favour of the faithful rebuild
- [x] Boot any firmware boot entry via `BootNext`
- [x] Edit the firmware boot `Timeout`
- [x] Reboot into vendor setup via `OsIndications` (when the firmware supports it)
- [x] Scripted headless QEMU run that captures screenshots

## Phase 2: A menu worth living in

- [x] Reorder `BootOrder`, enable/disable entries, and pick a default entry
      (Game ◀ Boot)
- [x] Apps page: find `.efi` apps on every drive, run one, come back to the menu
- [x] Our own auto-boot countdown (boot the default entry after N seconds
      unless a key is pressed), configurable from the menu
- [ ] Settings page for GameCoob itself, stored in our own NVRAM variable
      under a GameCoob vendor GUID: intro on/off, palette, countdown, resolution
- [ ] Pick the best GOP mode (native resolution) and scale the UI with it
- [ ] Smoother text: a proportional font of our own design, anti-aliased
- [x] System info page: CPU, memory, firmware version, Secure Boot state
      (Settings ▲ Firmware ▸ System information)
- [ ] Calendar/clock page in the spirit of the console's calendar screen

## Phase 3: Look and feel closer to the console

- [ ] Gouraud shading and per-vertex color so cubes glow like the original
- [x] Optional assets from the user's own `ipl.bin` (see "Assets" below):
      models, textures and animations loaded at runtime from the ESP
- [x] Reimplement the intro by decompiling BS2: the cube path, timings,
      camera, shake, wordmark animation and spin-out follow the IPL's code
- [ ] Port the main menu (the glass cube with Game Play, Memory Card,
      Calendar and Options) from the decompiled BS2 menu code
- [x] Boot jingle and spin whoosh from the IPL's own audio
- [ ] More easter eggs in spirit: held buttons that change the intro, a
      secret sound or palette on certain dates, a hidden "cube" menu toy

## Phase 4: Input and sound

- [x] USB game controller input over the firmware's USB I/O protocol:
      GameCube adapters (Wii U mode), Xbox 360 / One, generic HID gamepads;
      keyboard stays on alongside
- [x] Controls page: remap keys and pad buttons, saved in a UEFI variable
      (`GameCoobControls`)
- [x] Stick dead zone, per-pad stick calibration, rumble (Off / Weak /
      Strong), GameCube adapter remaps, Switch Pro Controller over USB
- [ ] Mouse/pointer support through the Simple Pointer protocol
- [x] Intro audio through Intel HDA (own driver, `src/hda.rs`); the
      original sounds play only from the user's dump, none are shipped
- [x] The IPL's sequence (`iplrom.com`) and every menu sound (docs/AUDIO.md)

## Phase 5: Real BIOS settings (HII)

UEFI firmware describes its setup menus as HII forms: every option, its
allowed values, and the variable it lives in (usually `Setup`).

- [x] Enumerate HII packages through `EFI_HII_DATABASE_PROTOCOL` (`src/hii`)
- [x] Parse IFR form opcodes (forms, one-of, checkbox, numeric, string, refs,
      suppress/grey-out/disable conditions)
- [x] Read and write values through `EFI_HII_CONFIG_ROUTING_PROTOCOL`, the same
      path the vendor setup screen uses, never raw offsets into `Setup`
- [x] Render forms in our UI (Settings > Firmware)
- [x] Search across all forms (Firmware ▸ Search settings, keyboard)
- [x] Safety: changes are only staged until Review lists them (old and new
      value) and Save is picked; the old bytes are backed up to
      `\EFI\GameCoob\Setup` first (no backup, no save); Backups puts one back;
      questions with driver callbacks, read-only or greyed out are never changed
- [x] Test on OVMF first
- [ ] Real boards (vendor forms vary a lot): "Save forms to the boot drive" on
      the Firmware page writes `hii.bin` + `config.txt`; `tools/hii-tool` reads them
- [ ] Questions with driver callbacks, strings, dates and passwords

## Phase 6 (optional): Inside the firmware

For an intro that starts the instant you press power, GameCoob would become a
DXE driver inside the firmware image, possibly replacing the Form Browser so
every vendor setting renders through our UI natively.

- Needs a supported board, an SPI programmer (CH341A) and a backup of the chip
- Intel Boot Guard / AMD PSP enforcement blocks modified firmware on many boards
- Tooling: UEFITool to repack, EDK2 to build the driver

This is a stretch goal and stays out of scope until phases 2 to 5 are solid.
The research (what blocks it, the routes, and what to try first) is in
[DXE.md](DXE.md).

## Assets

This repository only ever contains original code and art. Nintendo's assets
are used only by the person who owns the console, from their own dump:

1. Dump `ipl.bin` from your own GameCube with Swiss.
2. Copy it to the boot partition as `\EFI\GameCoob\ipl.bin`. GameCoob
   descrambles it at startup and reads the models, textures, animations and
   the cube's path straight from it (`src/ipl`). Without it, GameCoob says
   where the dump goes and hands back to the firmware's next boot entry.
3. For inspecting a dump, the extractor (currently at `tools/ipl-extract` in
   the project's shared files) writes textures, models, fonts, audio and
   strings to a folder.

Extracted output must never be committed. The extractor will move into this
repo under `tools/` once it settles; its output paths are already gitignored
by convention (`ipl-extracted/`, `*.ipl.bin`).

## Testing

- Every change runs in QEMU + OVMF; `scripts/screenshots.py` drives the menu
  over QMP and saves PNGs, so visual changes can be reviewed in PRs
- Later: CI that builds the `.efi` and runs the screenshot script headless
- Real hardware checks before each release, starting with a USB stick boot
