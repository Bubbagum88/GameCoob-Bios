//! What the Firmware page's System information shows: processor, memory,
//! board and firmware (from SMBIOS), Secure Boot and the screen. Read once
//! when the menu starts; everything here only reads.

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use uefi::boot::{self, MemoryType};
use uefi::mem::memory_map::MemoryMap;
use uefi::proto::pi::mp::MpServices;
use uefi::runtime::{self, VariableVendor};
use uefi::table::cfg::ConfigTableEntry;
use uefi::{cstr16, system};

/// (label, value) rows, in order.
pub fn collect(screen: (usize, usize)) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = Vec::new();
    let mut add = |k: &str, val: String| {
        if !val.trim().is_empty() {
            v.push((String::from(k), val));
        }
    };
    add("Processor", cpu_brand());
    if let Some(n) = processors() {
        add("Processors", format!("{n}"));
    }
    add("Memory", memory());
    let sm = smbios();
    add("System", join2(&sm.sys_maker, &sm.sys_product));
    add("Board", join2(&sm.board_maker, &sm.board_product));
    add("BIOS", join2(&sm.bios_vendor, &sm.bios_version));
    add("BIOS date", sm.bios_date.clone());
    let rev = system::firmware_revision();
    add("Firmware", format!("{} (rev. {:#x})", system::firmware_vendor(), rev));
    let u = system::uefi_revision();
    add("UEFI", format!("{}.{}", u.major(), u.minor() / 10));
    add("Secure Boot", secure_boot());
    add("Screen", format!("{} x {}", screen.0, screen.1));
    add("GameCoob", String::from(env!("CARGO_PKG_VERSION")));
    v
}

fn join2(a: &str, b: &str) -> String {
    let (a, b) = (a.trim(), b.trim());
    match (a.is_empty(), b.is_empty()) {
        (true, _) => b.to_string(),
        (_, true) => a.to_string(),
        _ if b.starts_with(a) => b.to_string(),
        _ => format!("{a} {b}"),
    }
}

/// CPUID's brand string (leaves 0x80000002..4).
fn cpu_brand() -> String {
    use core::arch::x86_64::__cpuid;
    let max = __cpuid(0x8000_0000).eax;
    if max < 0x8000_0004 {
        return String::new();
    }
    let mut b = Vec::with_capacity(48);
    for leaf in 0x8000_0002u32..=0x8000_0004 {
        let r = __cpuid(leaf);
        for x in [r.eax, r.ebx, r.ecx, r.edx] {
            b.extend_from_slice(&x.to_le_bytes());
        }
    }
    let s: String = b.iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
    // some brand strings are padded with runs of spaces
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn processors() -> Option<usize> {
    let h = boot::get_handle_for_protocol::<MpServices>().ok()?;
    let params = boot::OpenProtocolParams { handle: h, agent: boot::image_handle(), controller: None };
    // SAFETY: only queried here, never kept (the render loop holds it
    // exclusively later).
    let mp = unsafe { boot::open_protocol::<MpServices>(params, boot::OpenProtocolAttributes::GetProtocol) }.ok()?;
    mp.get_number_of_processors().ok().map(|n| n.enabled)
}

/// RAM the OS can use: every memory map entry that isn't reserved,
/// MMIO or unusable.
fn memory() -> String {
    let Ok(map) = boot::memory_map(MemoryType::LOADER_DATA) else { return String::new() };
    let usable = [
        MemoryType::CONVENTIONAL,
        MemoryType::LOADER_CODE,
        MemoryType::LOADER_DATA,
        MemoryType::BOOT_SERVICES_CODE,
        MemoryType::BOOT_SERVICES_DATA,
        MemoryType::RUNTIME_SERVICES_CODE,
        MemoryType::RUNTIME_SERVICES_DATA,
        MemoryType::ACPI_RECLAIM,
        MemoryType::ACPI_NON_VOLATILE,
    ];
    let pages: u64 = map.entries().filter(|d| usable.contains(&d.ty)).map(|d| d.page_count).sum();
    let mib = pages * 4096 >> 20;
    // round to the module size people know (firmware keeps a little)
    if mib >= 1024 {
        format!("{} GB", (mib + 512) / 1024)
    } else {
        format!("{mib} MB")
    }
}

fn secure_boot() -> String {
    let get = |n| runtime::get_variable_boxed(n, &VariableVendor::GLOBAL_VARIABLE).ok().and_then(|(b, _)| b.first().copied());
    match (get(cstr16!("SecureBoot")), get(cstr16!("SetupMode"))) {
        (Some(1), _) => String::from("On"),
        (_, Some(1)) => String::from("Off (setup mode)"),
        (Some(_), _) => String::from("Off"),
        _ => String::from("Not supported"),
    }
}

#[derive(Default)]
struct Smbios {
    bios_vendor: String,
    bios_version: String,
    bios_date: String,
    sys_maker: String,
    sys_product: String,
    board_maker: String,
    board_product: String,
}

/// The SMBIOS structure table from the 3.0 or 2.x entry point.
fn smbios() -> Smbios {
    let entry = system::with_config_table(|t: &[ConfigTableEntry]| {
        let find = |g| t.iter().find(|e| e.guid == g).map(|e| e.address as usize);
        find(ConfigTableEntry::SMBIOS3_GUID).map(|a| (a, true)).or_else(|| find(ConfigTableEntry::SMBIOS_GUID).map(|a| (a, false)))
    });
    let Some((ep, v3)) = entry else { return Smbios::default() };
    // SAFETY: the firmware's entry point structure, identity mapped.
    let (addr, len) = unsafe {
        let p = ep as *const u8;
        if v3 {
            if core::slice::from_raw_parts(p, 5) != b"_SM3_" {
                return Smbios::default();
            }
            let len = (p.add(0x0C) as *const u32).read_unaligned() as usize;
            let addr = (p.add(0x10) as *const u64).read_unaligned() as usize;
            (addr, len)
        } else {
            if core::slice::from_raw_parts(p, 4) != b"_SM_" {
                return Smbios::default();
            }
            let len = (p.add(0x16) as *const u16).read_unaligned() as usize;
            let addr = (p.add(0x18) as *const u32).read_unaligned() as usize;
            (addr, len)
        }
    };
    if addr == 0 || len == 0 || len > 1 << 20 {
        return Smbios::default();
    }
    // SAFETY: the table the entry point describes.
    parse(unsafe { core::slice::from_raw_parts(addr as *const u8, len) })
}

fn parse(t: &[u8]) -> Smbios {
    let mut out = Smbios::default();
    let mut at = 0;
    while at + 4 <= t.len() {
        let (ty, len) = (t[at], t[at + 1] as usize);
        if len < 4 || at + len > t.len() {
            break;
        }
        let f = &t[at..at + len];
        // the strings follow the formatted part, ending in two zeros
        let mut end = at + len;
        let strs_start = end;
        while end + 1 < t.len() && !(t[end] == 0 && t[end + 1] == 0) {
            end += 1;
        }
        let strs: Vec<&[u8]> = t[strs_start..end].split(|&c| c == 0).collect();
        let s = |i: usize| -> String {
            match f.get(i).copied() {
                Some(n) if n > 0 => strs.get(n as usize - 1).map(|b| b.iter().map(|&c| c as char).collect::<String>()).unwrap_or_default(),
                _ => String::new(),
            }
            .trim()
            .to_string()
        };
        match ty {
            0 => {
                out.bios_vendor = s(4);
                out.bios_version = s(5);
                out.bios_date = s(8);
            }
            1 => {
                out.sys_maker = s(4);
                out.sys_product = s(5);
            }
            2 => {
                out.board_maker = s(4);
                out.board_product = s(5);
            }
            127 => break,
            _ => {}
        }
        at = end + 2;
    }
    // placeholders vendors leave in
    for f in [&mut out.sys_maker, &mut out.sys_product, &mut out.board_maker, &mut out.board_product] {
        let l = f.to_ascii_lowercase();
        if l.contains("to be filled") || l == "default string" || l == "system product name" || l == "system manufacturer" {
            f.clear();
        }
    }
    out
}
