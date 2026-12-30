//! Standard UEFI global variables: boot entries, BootOrder, BootNext, Timeout,
//! and the OsIndications "boot to firmware UI" request.

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;
use uefi::runtime::{self, VariableAttributes, VariableVendor};
use uefi::{CStr16, CString16, cstr16};

const GLOBAL: &VariableVendor = &VariableVendor::GLOBAL_VARIABLE;

/// LOAD_OPTION_ACTIVE / LOAD_OPTION_HIDDEN from the spec.
const LOAD_OPTION_ACTIVE: u32 = 0x1;
const LOAD_OPTION_HIDDEN: u32 = 0x8;
/// EFI_OS_INDICATIONS_BOOT_TO_FW_UI.
const BOOT_TO_FW_UI: u64 = 0x1;

fn attrs() -> VariableAttributes {
    VariableAttributes::NON_VOLATILE | VariableAttributes::BOOTSERVICE_ACCESS | VariableAttributes::RUNTIME_ACCESS
}

fn read(name: &CStr16) -> Option<Vec<u8>> {
    runtime::get_variable_boxed(name, GLOBAL).ok().map(|(b, _)| b.into_vec())
}

fn le_u16s(b: &[u8]) -> Vec<u16> {
    b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect()
}

pub struct BootEntry {
    pub num: u16,
    pub desc: String,
    /// LOAD_OPTION_ACTIVE: the firmware tries it when booting.
    pub active: bool,
}

/// Active, visible entries in BootOrder order.
pub fn boot_entries() -> Vec<BootEntry> {
    boot_list().into_iter().filter(|e| e.active).collect()
}

/// Every visible entry in BootOrder order, turned off ones included.
pub fn boot_list() -> Vec<BootEntry> {
    boot_order().into_iter().filter_map(boot_entry).collect()
}

fn boot_order() -> Vec<u16> {
    read(cstr16!("BootOrder")).map(|b| le_u16s(&b)).unwrap_or_default()
}

fn boot_name(num: u16) -> Option<CString16> {
    CString16::try_from(format!("Boot{num:04X}").as_str()).ok()
}

fn boot_entry(num: u16) -> Option<BootEntry> {
    let data = read(&boot_name(num)?)?;
    // EFI_LOAD_OPTION: u32 Attributes, u16 FilePathListLength, CHAR16 Description[]...
    if data.len() < 8 {
        return None;
    }
    let attr = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if attr & LOAD_OPTION_HIDDEN != 0 {
        return None;
    }
    let desc: Vec<u16> = le_u16s(&data[6..]).into_iter().take_while(|&c| c != 0).collect();
    Some(BootEntry { num, desc: String::from_utf16_lossy(&desc), active: attr & LOAD_OPTION_ACTIVE != 0 })
}

/// The Boot#### that started this boot (GameCoob itself, when the
/// firmware started it from an entry).
pub fn boot_current() -> Option<u16> {
    read(cstr16!("BootCurrent")).filter(|b| b.len() >= 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

/// Put the visible entries in the order `visible`. Hidden entries (and
/// any not listed) keep their places in BootOrder; the listed ones fill
/// the places the listed ones had, in the new order.
pub fn set_boot_order(visible: &[u16]) -> uefi::Result {
    let mut order = boot_order();
    let mut next = visible.iter().copied();
    for slot in order.iter_mut() {
        if visible.contains(slot) {
            if let Some(n) = next.next() {
                *slot = n;
            }
        }
    }
    let bytes: Vec<u8> = order.iter().flat_map(|n| n.to_le_bytes()).collect();
    runtime::set_variable(cstr16!("BootOrder"), GLOBAL, attrs(), &bytes)
}

/// Turn Boot#### on or off (LOAD_OPTION_ACTIVE); the firmware skips an
/// entry that is off. Its other bytes and the variable's attributes stay.
pub fn set_boot_active(num: u16, on: bool) -> uefi::Result {
    let name = boot_name(num).ok_or(uefi::Status::INVALID_PARAMETER)?;
    let (data, va) = runtime::get_variable_boxed(&name, GLOBAL)?;
    let mut data = data.into_vec();
    if data.len() < 8 {
        return Err(uefi::Status::VOLUME_CORRUPTED.into());
    }
    let mut attr = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
    if on {
        attr |= LOAD_OPTION_ACTIVE;
    } else {
        attr &= !LOAD_OPTION_ACTIVE;
    }
    data[..4].copy_from_slice(&attr.to_le_bytes());
    runtime::set_variable(&name, GLOBAL, va, &data)
}

/// Description of the boot entry GameCoob makes for a disc when the
/// firmware has none for the drive.
const DISC_ENTRY: &str = "GameCoob disc";
/// Where GameCoob looks for a free Boot#### for that entry.
const DISC_ENTRY_FIRST: u16 = 0xC0B0;

/// Boot#### whose device path is exactly `dp` (a whole drive, which the
/// firmware's boot manager expands to the disc's `\EFI\BOOT` loader).
/// The firmware's own entry for the drive if it has one (in BootOrder,
/// hidden or not), else one GameCoob writes and keeps out of BootOrder
/// so it only ever runs through BootNext.
pub fn boot_entry_for_device(dp: &[u8]) -> uefi::Result<u16> {
    let order = read(cstr16!("BootOrder")).map(|b| le_u16s(&b)).unwrap_or_default();
    let option = |num: u16| {
        let name = CString16::try_from(format!("Boot{num:04X}").as_str()).ok()?;
        read(&name)
    };
    // EFI_LOAD_OPTION: Attributes, FilePathListLength, Description, FilePathList.
    let parts = |data: &[u8]| -> Option<(String, Vec<u8>)> {
        let len = u16::from_le_bytes([*data.get(4)?, *data.get(5)?]) as usize;
        let desc: Vec<u16> = le_u16s(&data[6..]).into_iter().take_while(|&c| c != 0).collect();
        let at = 6 + (desc.len() + 1) * 2;
        Some((String::from_utf16_lossy(&desc), data.get(at..at + len)?.to_vec()))
    };
    for &num in &order {
        if let Some((_, path)) = option(num).as_deref().and_then(parts) {
            if path == dp {
                return Ok(num);
            }
        }
    }
    let mut free = None;
    for num in DISC_ENTRY_FIRST..DISC_ENTRY_FIRST + 16 {
        match option(num).as_deref().map(parts) {
            Some(Some((desc, _))) if desc == DISC_ENTRY => {
                free = Some(num);
                break;
            }
            None if free.is_none() => free = Some(num),
            _ => {}
        }
    }
    let num = free.ok_or(uefi::Status::OUT_OF_RESOURCES)?;
    let mut data = Vec::new();
    data.extend_from_slice(&LOAD_OPTION_ACTIVE.to_le_bytes());
    data.extend_from_slice(&(dp.len() as u16).to_le_bytes());
    for c in DISC_ENTRY.encode_utf16().chain([0]) {
        data.extend_from_slice(&c.to_le_bytes());
    }
    data.extend_from_slice(dp);
    let name = CString16::try_from(format!("Boot{num:04X}").as_str()).map_err(|_| uefi::Status::INVALID_PARAMETER)?;
    runtime::set_variable(&name, GLOBAL, attrs(), &data)?;
    Ok(num)
}

pub fn timeout() -> Option<u16> {
    read(cstr16!("Timeout")).filter(|b| b.len() >= 2).map(|b| u16::from_le_bytes([b[0], b[1]]))
}

pub fn set_timeout(secs: u16) -> uefi::Result {
    runtime::set_variable(cstr16!("Timeout"), GLOBAL, attrs(), &secs.to_le_bytes())
}

/// Make the next boot (only) use Boot####.
pub fn set_boot_next(num: u16) -> uefi::Result {
    runtime::set_variable(cstr16!("BootNext"), GLOBAL, attrs(), &num.to_le_bytes())
}

/// GameCoob's own variables.
const GAMECOOB: &VariableVendor = &VariableVendor(uefi::guid!("87765b71-c5f6-4fb3-bec0-a85ab35948df"));

/// Minimal mode (the menu as close to the console's as it gets), saved as
/// `GameCoobMinimal` (one byte, 1 = on). Off when unset.
pub fn minimal() -> bool {
    runtime::get_variable_boxed(cstr16!("GameCoobMinimal"), GAMECOOB)
        .ok()
        .is_some_and(|(b, _)| b.first() == Some(&1))
}

pub fn set_minimal(on: bool) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobMinimal"), GAMECOOB, attrs(), &[on as u8])
}

/// The Controls page's key and gamepad bindings, saved as
/// `GameCoobControls` ([`crate::input::Bindings::encode`]). The defaults
/// when unset.
pub fn controls() -> Option<Vec<u8>> {
    runtime::get_variable_boxed(cstr16!("GameCoobControls"), GAMECOOB).ok().map(|(b, _)| b.into_vec())
}

pub fn set_controls(bytes: &[u8]) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobControls"), GAMECOOB, attrs(), bytes)
}

/// GameCoob's intro logo option ("GAMECOOB" instead of the console's
/// "GAMECUBE"), saved as `GameCoobLogo` (one byte, 0 = the console's).
/// GameCoob's when unset.
pub fn coob_logo() -> bool {
    runtime::get_variable_boxed(cstr16!("GameCoobLogo"), GAMECOOB)
        .ok()
        .is_none_or(|(b, _)| b.first() != Some(&0))
}

pub fn set_coob_logo(on: bool) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobLogo"), GAMECOOB, attrs(), &[on as u8])
}

/// The Boot Jingle option, saved as `GameCoobJingle` (one byte: the
/// `Sound_Play` id, 0 the normal jingle, 1 the four-player Z egg, 2 the
/// one-player one). Normal when unset.
pub fn jingle() -> u8 {
    runtime::get_variable_boxed(cstr16!("GameCoobJingle"), GAMECOOB)
        .ok()
        .and_then(|(b, _)| b.first().copied())
        .filter(|&j| j < 3)
        .unwrap_or(0)
}

pub fn set_jingle(j: u8) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobJingle"), GAMECOOB, attrs(), &[j])
}

/// The main menu's Auto boot wait (the Boot page), saved as
/// `GameCoobAutoBoot` (one byte: seconds, 0 = off). Off when unset.
pub fn auto_boot() -> u8 {
    runtime::get_variable_boxed(cstr16!("GameCoobAutoBoot"), GAMECOOB).ok().and_then(|(b, _)| b.first().copied()).unwrap_or(0)
}

pub fn set_auto_boot(secs: u8) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobAutoBoot"), GAMECOOB, attrs(), &[secs])
}

/// The black hold before the intro ([`crate::display`]), saved as
/// `GameCoobIntroDelay` (one byte: seconds, 0xFF = Auto). Auto (`None`)
/// when unset.
pub fn intro_delay() -> Option<u8> {
    runtime::get_variable_boxed(cstr16!("GameCoobIntroDelay"), GAMECOOB)
        .ok()
        .and_then(|(b, _)| b.first().copied())
        .filter(|&s| s != 0xFF)
}

pub fn set_intro_delay(secs: Option<u8>) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobIntroDelay"), GAMECOOB, attrs(), &[secs.unwrap_or(0xFF)])
}

/// Vendor of the launch request: `launch::VENDOR_GUID`, which the OS-side
/// helper reads it under (shared with the card slot variables, `fs.rs`).
const LAUNCH: &VariableVendor = &VariableVendor(uefi::guid!("edc5e45c-31db-47a4-8969-2fe623cc0605"));

/// The launch request (`GameCoobLaunch`, UTF-8 text), if one was ever set.
pub fn launch_request() -> Option<Vec<u8>> {
    runtime::get_variable_boxed(cstr16!("GameCoobLaunch"), LAUNCH).ok().map(|(b, _)| b.into_vec())
}

/// Store a launch request. Runtime access, so the OS can read it.
pub fn set_launch_request(text: &str) -> uefi::Result {
    runtime::set_variable(cstr16!("GameCoobLaunch"), LAUNCH, attrs(), text.as_bytes())
}

pub fn firmware_ui_supported() -> bool {
    read(cstr16!("OsIndicationsSupported"))
        .filter(|b| b.len() >= 8)
        .map(|b| u64::from_le_bytes(b[..8].try_into().unwrap()) & BOOT_TO_FW_UI != 0)
        .unwrap_or(false)
}

/// Ask the firmware to open its setup screen on the next boot.
pub fn request_firmware_ui() -> uefi::Result {
    let cur = read(cstr16!("OsIndications"))
        .filter(|b| b.len() >= 8)
        .map(|b| u64::from_le_bytes(b[..8].try_into().unwrap()))
        .unwrap_or(0);
    runtime::set_variable(cstr16!("OsIndications"), GLOBAL, attrs(), &(cur | BOOT_TO_FW_UI).to_le_bytes())
}
