# GameCoob-Bios

A UEFI boot app that makes any x86-64 PC start up like a GameCube: the
console's own intro and cube menu, rebuilt from your own IPL dump, where you
pick what to boot and change firmware boot settings.

It runs after your motherboard's firmware and before any operating system, so
nothing gets flashed and nothing can be bricked. If something goes wrong, your
normal boot menu is still there.

The repository also holds a (future) matching decompilation of the GameCube IPL's BS2
program (the intro and menus), aiming to rebuild every unit byte for byte with
the original CodeWarrior compiler, starting with PAL 1.0 and later every IPL
revision. The app is original Rust written from specs drawn from that work.

No Nintendo binaries or assets ship here. Both the app and the decomp read
everything they need from an `ipl.bin` you dump from your own console.

## Decomp progress

[![total](decomp/progress/badge-total.svg)](decomp/README.md) [![code](decomp/progress/badge-code.svg)](decomp/README.md) [![functions](decomp/progress/badge-functions.svg)](decomp/README.md)

[![BS2 decomp progress](decomp/progress/progress.svg)](decomp/README.md)

The matching decompilation of the IPL's BS2 program lives in [decomp/](decomp/README.md).

## What works today

- **The real GameCube intro, from your own console.** Put the `ipl.bin` you
  dumped from your GameCube at `\EFI\GameCoob\ipl.bin` on the boot
  partition and GameCoob plays the console's own boot animation: the cube
  drop, the rolling "G" with its fading trail, the flip and slam, the shake,
  the logo and the animated NINTENDO GAMECUBE wordmark, then the spin into
  the glass cube. The choreography was reimplemented from a decompilation of
  the IPL's BS2 program; the models and textures are read from your dump at
  boot. Hold **Enter** (the A button) while the cube rolls to spin it, as on
  the console. Esc skips.
- **The cube menu.** Game Play lists your firmware's boot entries and boots
  the one you pick (via the standard `BootNext` variable). Options changes
  the firmware boot menu timeout (the `Timeout` variable). F10 opens the
  system dialog: Firmware Setup (reboots into your vendor's BIOS setup via
  `OsIndications`), Restart and Power Off.
- **Sub-menus.** Turning the cube up (Game Play), down (Memory) or left
  (Options) keeps the same cube rolling: that side becomes a new front
  with its own sides, turned to and entered with A as on the console.
  Game: Game Play (up, the
  console's screen), Boot (left), Apps (right).
  Memory: Memory Card (down, the console's screen), Files (left), Drives
  (right). Settings: Console
  (left, the Options screen), Firmware (up), Controls (down). Each sub-menu has at most three sides; the fourth, the way it rolled in, goes back.
  B, or turning back the way it came, rolls back to the main front. Their labels use the console's own
  lettering, cut letter by letter from your dump's label pictures; the few
  letters the IPL never drew come from M PLUS 1p (SIL Open Font License). Drives lists
  the PC's disks (bus, model, size, removable) with their partitions
  (type, size, FAT label and free space).
- **Boot order.** Game ◀ Boot is the firmware's boot menu: every boot
  entry in `BootOrder` order. START boots one once (`BootNext`); A opens
  Boot it now, Make it first, Move it (carry it up or down the list) and
  Turn it off / on (the entry's `LOAD_OPTION_ACTIVE` bit, so the firmware
  skips it). Changes are written at once. The entry GameCoob started from
  (`BootCurrent`) and the last entry that is on can't be turned off.
  The last row, Auto boot (off, 3, 5, 10, 30 or 60 seconds, saved as
  `GameCoobAutoBoot`), makes the main menu count down and boot the first
  entry that is on, other than GameCoob's own; any button stops it.
- **Apps.** Game ▶ Apps lists the UEFI apps on every drive the firmware
  can read (the root, `\EFI\GameCoob\Apps` first, then two folders deep
  under `\EFI`): the UEFI Shell, memory testers, flashers, other boot
  loaders. A starts one; when it exits, the menu comes back. Put your own
  tools in `\EFI\GameCoob\Apps`. GameCoob keeps the PC's other processors
  while an app runs, so an app that wants them (a multi-core memory test)
  gets only the first one for now.
- **Search settings.** Settings ▲ Firmware ▸ Search settings: type part
  of a setting's name on the keyboard to find it on every firmware page;
  A opens that page on it.
- **System information.** Settings ▲ Firmware ▸ System information shows
  the processor, how many cores, memory, the system and board names, BIOS
  version and date (from SMBIOS), the UEFI version, Secure Boot and the
  screen mode.
- **BIOS settings.** Settings ▲ Firmware lists the PC's own setup pages
  (whatever the firmware publishes as HII forms) and their options with
  their current values. Left / Right (or A) change an option; nothing is
  written until Review and save lists every change and you pick Save. The
  old values are first backed up to `\EFI\GameCoob\Setup\backup-*.cfg` on
  the boot drive (no backup, no save), and Backups puts one back. Options
  the firmware locks, greys out or handles with its own code are shown,
  not changed. "Save forms to the boot drive" writes `hii.bin` and
  `config.txt` there for `tools/hii-tool`, which prints them on a PC.
- **Minimal mode.** For the menu exactly as on the console: no sub-cubes,
  Memory Card and Options open their own screens again, and the cube keeps
  the console's labels. The intro always shows the console's GAMECUBE
  logo (the Intro Logo row is locked), it spins to the menu without
  GameCoob's one-second pause, and Options and Calendar keep the console's
  own titles. Toggle it in the system menu (F10, PS/Home on a pad, or
  Settings ▲ Firmware); it is saved in a UEFI variable (`GameCoobMinimal`).
  What stays: Options' second row still sets the firmware boot timeout,
  START with no disc still opens the game list, and F10 still works.
- **Slow monitors and TVs.** A screen on an external port (HDMI,
  DisplayPort, DVI, VGA, a dock) can take a second or more to show a
  picture, so the intro waits on black first, from the app's start: Auto
  picks 3 s for a TV, 2 s for a monitor, none for a laptop's own panel or a
  virtual machine (read from the outputs' ACPI display types), 1.5 s when
  the graphics driver does not say. Set it in the system menu (F10, Intro
  Delay: Auto, 0, 1, 2, 3 or 5 s); it is saved as `GameCoobIntroDelay`.
- **Your own memory cards.** Put card images (`.raw`, `.mcp` or `.gcp` from
  Dolphin, Nintendont, a MemCard PRO GC and the like, any size from 59 to
  2043 blocks) at `\EFI\GameCoob\cards\slot-a.raw` and `slot-b.raw` and the
  Memory Card screen shows their saves, banners and icons; Copy, Move, Erase
  and Format work on them and are written back to the files (the first
  change of each boot keeps the old file as `slot-a.raw.bak`). Without card
  images, both slots hold made-up test cards. `tools/card-tool` converts
  saves between `.gci`, `.gcs` and `.sav` and builds or unpacks card images
  on the PC.
- **Card Files.** A file explorer for memory card files on every drive the
  firmware can read (FAT partitions and USB sticks): put a card image in
  slot A or B, make a new blank card of any size, unpack a card into a
  Dolphin-style folder of `.gci` saves or pack such a folder into a card,
  convert saves between `.gci`, `.gcs` and `.sav`, copy a save onto the
  card in a slot, and export saves from it. It is the Files side of the
  Memory cube. The card put in each slot (or a slot left empty) is
  remembered in a UEFI variable and comes back on the next boot; if that
  drive is gone, the slot falls back to `slot-a.raw`/`slot-b.raw`.
- **No dump, no show.** Without `ipl.bin`, GameCoob says where to put it and
  hands back to the firmware, which boots its next entry.

## Screenshots

Rendered by `tools/intro-render` and `tools/menu-render` from a PAL 1.0 dump.
The NINTENDO GAMECUBE wordmark is blanked out of these images.

**Intro**: the cube drop, the rolling "G", the logo, and the spin into the glass cube.

![Intro frames](docs/images/intro.jpg)

**Cube menu**

![Cube menu](docs/images/cube-menu.jpg)

**Game Play**: real IPL in Dolphin (left) and GameCoob (right) at the same frame.

![Game Play, real IPL vs GameCoob](docs/images/game-play-vs-real.jpg)

**Memory Card**: the save browser, here with fake test cards in both slots.

![Memory Card](docs/images/memory-card.jpg)

**Options**: the firmware boot menu timeout.

![Options](docs/images/options.jpg)

**Calendar**: the firmware clock.

![Calendar](docs/images/calendar.jpg)

## Assets and Nintendo content

Everything in this repository was written by this project, plus reference
material: screenshots rendered from a dump or captured from the real IPL in
Dolphin (wordmark removed), and specs and symbol maps written from studying
the IPL. Nintendo's binaries, models, textures, fonts and sounds are
**never** committed here; the decomp is hand-written C that rebuilds the
original program when compiled. GameCoob reads the assets at boot from an
`ipl.bin` dump of your own console, if you provide one; see
[docs/ROADMAP.md](docs/ROADMAP.md).

## Download

Every push to `main` is built by GitHub Actions. Open the latest run under
[Actions → Build](https://github.com/Bubbagum88/GameCoob-Bios/actions/workflows/build.yml)
and download **GameCoob-boot-files**. It holds `EFI\BOOT\BOOTX64.EFI`; copy
the `EFI` folder to a FAT32 USB stick and add your dump as
`EFI\GameCoob\ipl.bin`.

## Build and run

You need Rust (stable) with the UEFI target, plus QEMU and OVMF to test.
Put your own files in `local/` (git ignores it): your dump as
`local/ipl.bin` and any reference videos in `local/reference/`. The build
scripts pick up `local/ipl.bin` automatically.

On Windows (PowerShell):

```powershell
scripts\build.ps1                         # build; boot files land in target\esp
scripts\build.ps1 -Run                    # same, then boot it in QEMU for Windows
scripts\build.ps1 -Usb F:                 # same, then copy to a FAT32 USB stick
```

To try a downloaded build in **QEMU** (`winget install SoftwareFreedomConservancy.QEMU`),
drop the GameCoob-boot-files zip (or its unzipped folder) into `local\` and run
`scripts\run-qemu.ps1`. It picks the newest build, adds your `local\ipl.bin`
and boots it. Add `-Fast` to use Windows Hypervisor Platform.

To try it in **VMware Workstation**, unzip the download (or run
`scripts\build.ps1`) into `local\`, then run `scripts\make-vm.ps1`. It asks
for administrator rights, builds a small virtual disk with the boot files and
your `local\ipl.bin`, and writes `local\vm\GameCoob.vmx`; open that in VMware
and power it on. Re-run the script after each new download.

On Linux:

```sh
rustup target add x86_64-unknown-uefi
sudo apt install qemu-system-x86 ovmf     # Debian/Ubuntu

cargo build --release                     # -> target/x86_64-unknown-uefi/release/gamecoob.efi
scripts/run-qemu.sh                       # boots it in a QEMU window
IPL=~/ipl.bin scripts/run-qemu.sh         # same, with a dump from somewhere other than local/
scripts/screenshots.py out/               # headless run that saves PNGs (needs Pillow and your dump)
```

Keys (`src/input.rs` has the full table): arrow keys are the d-pad, Enter or A is A
(hold to spin the cube), Esc or Backspace is B, Space or S is START, X / Y / Q / E
are X, Y, L and R, and z held at boot (shift-Z for all four controllers) picks an
easter-egg jingle. Esc skips the intro, F10 opens the system dialog, R is the
reset switch and F3 shows frame timings. Held arrows repeat at the IPL's own rate.

These are the defaults. **Settings > Controls** remaps them: pick a GameCube button
or one of the app's keys (System Menu, Disc Tray, Slot A/B Card, Reset, Skip Intro,
Frame Times), press A, then press the new key or button within 5 seconds.
A key changes the Keyboard column, a USB pad's button the Pad column and a GameCube
controller's button (on an adapter) the GC Pad column; the new one leaves whatever
it did before (only Skip Intro can share a key with a button). Below the buttons:

- **Dead Zone** (left / right, 0-40%, default 12%): how far a stick must tilt
  before it counts; the rest of its travel still reaches full tilt.
- **Rumble** (Off / Weak / Strong, default Weak): a pad buzzes briefly when it is
  plugged in (or a GameCube controller into an adapter), and when this changes.
  Pads that rumble: GameCube controllers on a Wii U adapter (with its power plug
  in), Xbox 360 / One, Switch Pro, DualShock 4 and DualSense.
- **Calibrate**: let go of the sticks and press A on the pad, then roll both
  sticks around their edges and press A again. Fixes a stick that drifts or does
  not reach full tilt; kept per pad model (and adapter port), up to 8.

The last row puts everything back to the
defaults. The bindings and settings are saved in the `GameCoobControls` UEFI variable. If a
remap takes the last key of A, B, START or a direction, its default key comes back
where it is free, and on the Controls page Enter and Esc always work as A and B if
those have no key.

USB controllers work alongside the keyboard (`src/gamepad/`), plugged in before
or while GameCoob runs:

- **GameCube controllers on an adapter**: the Wii U GameCube adapter (057e:0337),
  and third-party adapters (Mayflash and others) switched to their "Wii U" mode.
  Each port is that controller, so all four ports work for the Z easter egg.
- **Xbox 360 and Xbox One wired controllers**, and pads that use their protocols.
- **Switch Pro Controller** over USB (057e:2009), and pads that copy it.
- **Any other USB HID gamepad or joystick** (PlayStation pads, generic pads,
  adapters in "PC" mode with one joystick per port).

On non-GameCube pads the bottom face button is A, the right one B, the left one
X, the top one Y; the triggers are L and R, either shoulder is Z, and the Xbox / PS
/ Home button opens the system dialog. Generic pads are read by button number in
the usual DirectInput order (PlayStation layout); one that differs can be remapped
on the Controls page. On a Switch Pro Controller that means its B is A and its A
is B (by position, like the rest). GameCube controllers on an adapter play as
themselves until remapped in the GC Pad column. The firmware's own USB stack does the transport, so
the firmware must have USB enabled (if a USB keyboard works in its setup screen,
pads work too).

`scripts/fake-gamepad.py` serves a made-up adapter, Xbox 360 pad, HID pad or Switch
Pro Controller to QEMU over usbredir (it logs the rumble packets it gets), with scripted button presses, for testing without hardware.

### On real hardware

1. Copy `gamecoob.efi` to a FAT32 USB stick as `EFI/BOOT/BOOTX64.EFI`.
2. Boot from the stick (Secure Boot must be off for now; the app is unsigned).
3. To make it your everyday boot screen, add it as the first boot entry, and
   turn on your firmware's quiet/fast boot to hide the vendor logo.

PCs with only a legacy BIOS (no UEFI) can still run it: in QEMU with the PC's real
USB pads passed through, or from a Clover USB stick that brings its own UEFI layer.
See [docs/REAL-HARDWARE.md](docs/REAL-HARDWARE.md).

## Layout

```
src/
  main.rs    entry point: load the dump, graphics setup, hand over to the intro
  boot_intro.rs  loads ipl.bin from the ESP and runs the intro and menu on all CPU cores
  input.rs   key and gamepad bindings to the emulated GameCube controllers and app actions
  gamepad/   USB controllers over the firmware's USB I/O protocol: GameCube adapters,
             Xbox pads, HID gamepads (report.rs decodes the reports; host-tested)
  bs2/       the intro and cube menu rebuilt from BS2: cube and scene state machines,
             GX-style TEV renderer and banded rasterizer, J3D animations, menus
  ipl/       ipl.bin parsing: descrambling, resource archive, Yay0, J3D, textures
  fs.rs      the firmware's file systems (SimpleFileSystem) for Card Files
  card/      memory card images (.raw/.mcp/.gcp, 59 to 2043 blocks) and saves
             (.gci, .gcs, .sav): read, write, convert, banners and icons
  gfx.rs     backbuffer: scales each frame to a 4:3 picture, one GOP blit
  firmware.rs  menu actions: BootNext, Timeout, firmware setup, restart, power off
  vars.rs    UEFI variables: Boot####, BootOrder, BootNext, Timeout, OsIndications
  clock.rs   TSC-based timer for frame-rate-independent animation
scripts/     build.ps1 (Windows build), QEMU runner, screenshot automation
local/       your own dump and reference files, never committed
tools/       host-side checks: ipl-preview (models to PNG), intro-render and menu-render (frames to PNG),
             card-tool (memory card images and saves on the PC; `cargo test` there tests src/card),
             hii-tool (prints a firmware's setup forms from the Firmware page's export; tests src/hii)
docs/        roadmap, DXE.md (firmware-level research)
```

## Roadmap

See [docs/ROADMAP.md](docs/ROADMAP.md) for the full plan: real BIOS options
through HII, controller input, intro audio, optional assets from your own IPL
dump, and the long-term firmware-level version.
