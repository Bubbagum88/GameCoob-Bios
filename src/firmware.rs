//! Firmware actions the menu carries out. Settings are standard UEFI
//! variables, so changes here are what the firmware itself will honor. The
//! actions that reset only return on failure, with a message saying why.

use alloc::format;
use alloc::string::String;
use uefi::Status;
use uefi::runtime::{self, ResetType};

use crate::vars;

pub const MAX_TIMEOUT: u16 = 30;

/// Write to COM1 directly: the firmware's console would draw over the
/// picture. Harmless on a PC without the port.
pub fn serial_write(s: &str) {
    for b in s.bytes() {
        // SAFETY: a byte to the standard COM1 data port.
        unsafe { core::arch::asm!("out dx, al", in("dx") 0x3f8u16, in("al") b, options(nomem, nostack)) };
    }
}

/// Restart the machine. The serial line tells scripts\run-qemu.ps1 to
/// start QEMU again: QEMU's Windows Hypervisor Platform backend can't
/// reset a running VM, so the script runs it with -no-reboot.
fn reset() -> ! {
    serial_write("GameCoob: reset\r\n");
    runtime::reset(ResetType::COLD, Status::SUCCESS, None)
}

/// Boot Boot#### next (BootNext), then restart.
pub fn boot_entry(num: u16) -> String {
    match vars::set_boot_next(num) {
        Ok(()) => reset(),
        Err(err) => format!("Could not set BootNext: {:?}", err.status()),
    }
}

/// Restart into the firmware's own setup screen.
pub fn firmware_setup() -> String {
    match vars::request_firmware_ui() {
        Ok(()) => reset(),
        Err(err) => format!("Could not request setup: {:?}", err.status()),
    }
}

pub fn restart() -> ! {
    reset()
}

pub fn power_off() -> ! {
    runtime::reset(ResetType::SHUTDOWN, Status::SUCCESS, None)
}

/// Store the firmware boot Timeout variable.
pub fn save_minimal(on: bool) -> Result<(), String> {
    vars::set_minimal(on).map_err(|err| format!("Could not save minimal mode: {:?}", err.status()))
}

pub fn save_controls(bytes: &[u8]) -> Result<(), String> {
    vars::set_controls(bytes).map_err(|err| format!("Could not save the controls: {:?}", err.status()))
}

pub fn save_coob_logo(on: bool) -> Result<(), String> {
    vars::set_coob_logo(on).map_err(|err| format!("Could not save the intro logo: {:?}", err.status()))
}

pub fn save_auto_boot(secs: u8) -> Result<(), String> {
    vars::set_auto_boot(secs).map_err(|err| format!("Could not save Auto boot: {:?}", err.status()))
}

pub fn save_jingle(j: u8) -> Result<(), String> {
    vars::set_jingle(j).map_err(|err| format!("Could not save the boot jingle: {:?}", err.status()))
}

pub fn save_intro_delay(secs: Option<u8>) -> Result<(), String> {
    vars::set_intro_delay(secs).map_err(|err| format!("Could not save the intro delay: {:?}", err.status()))
}

/// Save the visible boot entries' order as BootOrder.
pub fn save_boot_order(order: &[u16]) -> Result<(), String> {
    vars::set_boot_order(order).map_err(|err| format!("Could not save BootOrder: {:?}", err.status()))
}

/// Turn Boot#### on or off.
pub fn save_boot_active(num: u16, on: bool) -> Result<(), String> {
    vars::set_boot_active(num, on).map_err(|err| format!("Could not change Boot{num:04X}: {:?}", err.status()))
}

pub fn save_timeout(secs: u16) -> Result<(), String> {
    vars::set_timeout(secs).map_err(|err| format!("Could not save Timeout: {:?}", err.status()))
}

/// Set the firmware's wall clock (SetTime) to year, month 1..12, day, hour,
/// minute, second, keeping its time zone and daylight setting.
pub fn set_time(t: [i32; 6]) -> Result<(), String> {
    use uefi::runtime::{Daylight, Time, TimeParams};
    let (time_zone, daylight) = match runtime::get_time() {
        Ok(now) => (now.time_zone(), now.daylight()),
        Err(_) => (None, Daylight::empty()),
    };
    let [year, month, day, hour, minute, second] = t;
    let time = Time::new(TimeParams {
        year: year as u16,
        month: month as u8,
        day: day as u8,
        hour: hour as u8,
        minute: minute as u8,
        second: second as u8,
        nanosecond: 0,
        time_zone,
        daylight,
    })
    .map_err(|e| format!("Bad date: {e:?}"))?;
    // SAFETY: the app is single-threaded on the firmware side; the other
    // cores only rasterize and never call the firmware.
    unsafe { runtime::set_time(&time) }.map_err(|err| format!("Could not set the clock: {:?}", err.status()))
}
