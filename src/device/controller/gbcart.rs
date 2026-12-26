use crate::device;
#[cfg(target_os = "android")]
use crate::ui;

use std::io::{Read, Write};
const MBC3_RTC_SECONDS: usize = 0;
const MBC3_RTC_MINUTES: usize = 1;
const MBC3_RTC_HOURS: usize = 2;
const MBC3_RTC_DAYS_L: usize = 3;
const MBC3_RTC_DAYS_H: usize = 4;
const MBC3_RTC_REGS_COUNT: usize = 5;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct GbCart {
    pub enabled: bool,
    #[serde(skip)]
    pub rom: Vec<u8>,
    pub ram: Vec<u8>,
    pub ram_enabled: bool,
    pub mbc1_mode: bool,
    pub ram_bank: u16,
    pub rom_bank: u32,
    pub rtc_regs: [u8; MBC3_RTC_REGS_COUNT],
    pub rtc_regs_latch: [u8; MBC3_RTC_REGS_COUNT],
    pub last_elapsed_time: i64,
    pub rtc_base_time: i64,
    #[serde(skip, default)]
    pub ram_dirty: bool,
}

impl GbCart {
    fn cart_type(&self) -> CartType {
        match self.rom.get(0x147) {
            Some(0x03) => CartType::MBC1RamBatt,
            Some(0x10) => CartType::MBC3RamBattRtc,
            Some(0x13) => CartType::MBC3RamBatt,
            Some(0x1b) => CartType::MBC5RamBatt,
            _ => CartType::Unsupported,
        }
    }

    /// Clone everything except the ROM; `self.rom` is left untouched.
    pub fn clone_state_from(&mut self, other: &GbCart) {
        // Destructure so adding a field to GbCart forces this to be updated.
        let GbCart {
            enabled,
            rom: _,
            ram,
            ram_enabled,
            mbc1_mode,
            ram_bank,
            rom_bank,
            rtc_regs,
            rtc_regs_latch,
            last_elapsed_time,
            rtc_base_time,
            ram_dirty,
        } = other;
        self.enabled = *enabled;
        self.ram.clone_from(ram);
        self.ram_enabled = *ram_enabled;
        self.mbc1_mode = *mbc1_mode;
        self.ram_bank = *ram_bank;
        self.rom_bank = *rom_bank;
        self.rtc_regs = *rtc_regs;
        self.rtc_regs_latch = *rtc_regs_latch;
        self.last_elapsed_time = *last_elapsed_time;
        self.rtc_base_time = *rtc_base_time;
        self.ram_dirty = *ram_dirty;
    }
}

#[derive(PartialEq)]
enum CartType {
    Unsupported,
    MBC1RamBatt,
    MBC3RamBatt,
    MBC3RamBattRtc,
    MBC5RamBatt,
}

pub fn read_file(path: &str) -> Option<Vec<u8>> {
    #[cfg(target_os = "android")]
    let mut file = ui::android::get_file_from_uri(&std::path::PathBuf::from(path))?;
    #[cfg(not(target_os = "android"))]
    let mut file = std::fs::File::open(path).ok()?;

    let mut contents = vec![];
    file.read_to_end(&mut contents).ok()?;
    Some(contents)
}

pub fn init(gb_cart: &mut device::controller::gbcart::GbCart, rom: &[u8], ram: &[u8]) {
    gb_cart.rom = rom.to_vec();
    gb_cart.rtc_base_time = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let offset = match ram.len() % 8192 {
        44 => {
            gb_cart.ram = ram[..ram.len() - 44].to_vec();
            ram.len() - 44
        }
        48 => {
            gb_cart.ram = ram[..ram.len() - 48].to_vec();
            ram.len() - 48
        }
        _ => {
            gb_cart.ram = ram.to_vec();
            resize_ram(gb_cart);
            return;
        }
    };
    resize_ram(gb_cart);

    gb_cart.rtc_regs[MBC3_RTC_SECONDS] =
        u32::from_le_bytes(ram[offset..offset + 4].try_into().unwrap()) as u8;
    gb_cart.rtc_regs[MBC3_RTC_MINUTES] =
        u32::from_le_bytes(ram[offset + 4..offset + 8].try_into().unwrap()) as u8;
    gb_cart.rtc_regs[MBC3_RTC_HOURS] =
        u32::from_le_bytes(ram[offset + 8..offset + 12].try_into().unwrap()) as u8;
    gb_cart.rtc_regs[MBC3_RTC_DAYS_L] =
        u32::from_le_bytes(ram[offset + 12..offset + 16].try_into().unwrap()) as u8;
    gb_cart.rtc_regs[MBC3_RTC_DAYS_H] =
        u32::from_le_bytes(ram[offset + 16..offset + 20].try_into().unwrap()) as u8;

    gb_cart.rtc_regs_latch[MBC3_RTC_SECONDS] =
        u32::from_le_bytes(ram[offset + 20..offset + 24].try_into().unwrap()) as u8;
    gb_cart.rtc_regs_latch[MBC3_RTC_MINUTES] =
        u32::from_le_bytes(ram[offset + 24..offset + 28].try_into().unwrap()) as u8;
    gb_cart.rtc_regs_latch[MBC3_RTC_HOURS] =
        u32::from_le_bytes(ram[offset + 28..offset + 32].try_into().unwrap()) as u8;
    gb_cart.rtc_regs_latch[MBC3_RTC_DAYS_L] =
        u32::from_le_bytes(ram[offset + 32..offset + 36].try_into().unwrap()) as u8;
    gb_cart.rtc_regs_latch[MBC3_RTC_DAYS_H] =
        u32::from_le_bytes(ram[offset + 36..offset + 40].try_into().unwrap()) as u8;

    let saved_time = if ram.len() - offset == 48 {
        i64::from_le_bytes(ram[offset + 40..offset + 48].try_into().unwrap())
    } else {
        u32::from_le_bytes(ram[offset + 40..offset + 44].try_into().unwrap()) as i64
    };
    if saved_time > 0 {
        advance_rtc(&mut gb_cart.rtc_regs, gb_cart.rtc_base_time - saved_time);
    }
}

// Size cart RAM according to the ROM header so truncated/oversized save files don't
// cause out-of-bounds accesses.
fn resize_ram(gb_cart: &mut device::controller::gbcart::GbCart) {
    let size = match gb_cart.rom.get(0x149) {
        Some(0x01) => 0x800,
        Some(0x02) => 0x2000,
        Some(0x03) => 0x8000,
        Some(0x04) => 0x20000,
        Some(0x05) => 0x10000,
        _ => return,
    };
    if gb_cart.ram.len() != size {
        eprintln!(
            "TransferPak RAM file is {} bytes, expected {size}; resizing",
            gb_cart.ram.len()
        );
        gb_cart.ram.resize(size, 0);
    }
}

pub fn save(
    gb_cart: &mut device::controller::gbcart::GbCart,
    elapsed_time: i64,
    ram_path: &std::string::String,
) {
    if cfg!(target_os = "android") {
        gb_cart.ram_dirty = false;
        return;
    }

    let has_rtc = gb_cart.cart_type() == CartType::MBC3RamBattRtc;
    let prev_rtc = gb_cart.rtc_regs;
    if has_rtc {
        update_rtc_regs(gb_cart, elapsed_time);
    }
    let rtc_changed = has_rtc && gb_cart.rtc_regs != prev_rtc;

    if !gb_cart.ram_dirty && !rtc_changed {
        return;
    }

    if let Ok(file) = std::fs::File::create(ram_path) {
        let mut f = std::io::BufWriter::new(file);
        if let Err(e) = f.write_all(&gb_cart.ram) {
            eprintln!("Error saving TransferPak RAM to {ram_path}: {e}");
            return;
        }

        if has_rtc {
            let values: [u32; 10] = [
                gb_cart.rtc_regs[MBC3_RTC_SECONDS] as u32,
                gb_cart.rtc_regs[MBC3_RTC_MINUTES] as u32,
                gb_cart.rtc_regs[MBC3_RTC_HOURS] as u32,
                gb_cart.rtc_regs[MBC3_RTC_DAYS_L] as u32,
                gb_cart.rtc_regs[MBC3_RTC_DAYS_H] as u32,
                gb_cart.rtc_regs_latch[MBC3_RTC_SECONDS] as u32,
                gb_cart.rtc_regs_latch[MBC3_RTC_MINUTES] as u32,
                gb_cart.rtc_regs_latch[MBC3_RTC_HOURS] as u32,
                gb_cart.rtc_regs_latch[MBC3_RTC_DAYS_L] as u32,
                gb_cart.rtc_regs_latch[MBC3_RTC_DAYS_H] as u32,
            ];
            for value in values {
                if let Err(e) = f.write_all(&value.to_le_bytes()) {
                    eprintln!("Error saving TransferPak RAM to {ram_path}: {e}");
                    return;
                }
            }

            // rtc_regs are now in sync with rtc_base_time + elapsed_time. Emulated time can
            // run ahead of real time (fast forward). Clamp to now.
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs() as i64;
            let timestamp = (gb_cart.rtc_base_time + elapsed_time).min(now);
            if let Err(e) = f.write_all(&timestamp.to_le_bytes()) {
                eprintln!("Error saving TransferPak RAM to {ram_path}: {e}");
                return;
            }

            if let Err(e) = f.flush() {
                eprintln!("Error saving TransferPak RAM to {ram_path}: {e}");
                return;
            }
        }
        gb_cart.ram_dirty = false;
    } else {
        eprintln!("Error saving TransferPak RAM to {ram_path}");
    }
}

fn update_rtc_regs(cart: &mut device::controller::gbcart::GbCart, elapsed_time: i64) {
    let diff = elapsed_time - cart.last_elapsed_time;
    cart.last_elapsed_time = elapsed_time;
    advance_rtc(&mut cart.rtc_regs, diff);
}

fn advance_rtc(regs: &mut [u8; MBC3_RTC_REGS_COUNT], diff: i64) {
    // bit 6 of DAYS_H is the halt flag
    if diff <= 0 || regs[MBC3_RTC_DAYS_H] & 0x40 != 0 {
        return;
    }

    let mut total = regs[MBC3_RTC_SECONDS] as i64
        + regs[MBC3_RTC_MINUTES] as i64 * 60
        + regs[MBC3_RTC_HOURS] as i64 * 3600
        + diff;
    regs[MBC3_RTC_SECONDS] = (total % 60) as u8;
    total /= 60;
    regs[MBC3_RTC_MINUTES] = (total % 60) as u8;
    total /= 60;
    regs[MBC3_RTC_HOURS] = (total % 24) as u8;
    total /= 24;

    let days =
        ((((regs[MBC3_RTC_DAYS_H] & 0x01) as i64) << 8) | regs[MBC3_RTC_DAYS_L] as i64) + total;

    regs[MBC3_RTC_DAYS_L] = (days & 0xff) as u8;
    regs[MBC3_RTC_DAYS_H] &= !0x01;
    regs[MBC3_RTC_DAYS_H] |= ((days >> 8) & 1) as u8;

    // set carry bit if days overflow
    if days > 511 {
        regs[MBC3_RTC_DAYS_H] |= 0x80;
    }
}

fn read_rom(pif_ram: &mut [u8], rom: &[u8], offset: usize, data: usize, size: usize) {
    for i in 0..size {
        pif_ram[data + i] = if rom.is_empty() {
            0xff
        } else {
            rom[(offset + i) % rom.len()]
        };
    }
}

fn read_ram(pif_ram: &mut [u8], ram: &[u8], offset: usize, data: usize, size: usize) {
    for i in 0..size {
        pif_ram[data + i] = if ram.is_empty() {
            0xff
        } else {
            ram[(offset + i) % ram.len()]
        };
    }
}

fn write_ram(
    pif_ram: &[u8],
    cart: &mut device::controller::gbcart::GbCart,
    offset: usize,
    data: usize,
    size: usize,
) {
    if cart.ram.is_empty() {
        return;
    }
    let len = cart.ram.len();
    for i in 0..size {
        cart.ram[(offset + i) % len] = pif_ram[data + i];
    }
    cart.ram_dirty = true;
}

fn fill(pif_ram: &mut [u8], data: usize, size: usize, value: u8) {
    pif_ram[data..data + size].fill(value);
}

fn rom_offset(bank: u32, address: u16) -> usize {
    bank as usize * 0x4000 + (address & 0x3fff) as usize
}

fn ram_offset(bank: u16, address: u16) -> usize {
    bank as usize * 0x2000 + (address - 0xa000) as usize
}

fn mbc1_ram_bank(cart: &device::controller::gbcart::GbCart) -> u16 {
    // in ROM banking mode (mode 0) only RAM bank 0 is accessible
    if cart.mbc1_mode { cart.ram_bank } else { 0 }
}

fn write_mbc1(
    pif_ram: &[u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    let value = pif_ram[data + size - 1];
    if address < 0x2000 {
        cart.ram_enabled = value & 0xf == 0xa;
    } else if address < 0x4000 {
        let bank = value & 0x1f;
        cart.rom_bank = bank as u32;
        if cart.rom_bank == 0 {
            cart.rom_bank = 1;
        }
    } else if address < 0x6000 {
        cart.ram_bank = (value & 0x3) as u16;
    } else if address < 0x8000 {
        cart.mbc1_mode = (value & 0x1) != 0;
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            return;
        }
        let offset = ram_offset(mbc1_ram_bank(cart), address);
        write_ram(pif_ram, cart, offset, data, size);
    }
}

fn read_mbc1(
    pif_ram: &mut [u8],
    cart: &device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    if address < 0x4000 {
        read_rom(pif_ram, &cart.rom, rom_offset(0, address), data, size);
    } else if address < 0x8000 {
        read_rom(
            pif_ram,
            &cart.rom,
            rom_offset(cart.rom_bank, address),
            data,
            size,
        );
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            fill(pif_ram, data, size, 0xff);
            return;
        }
        let offset = ram_offset(mbc1_ram_bank(cart), address);
        read_ram(pif_ram, &cart.ram, offset, data, size);
    }
}

fn write_mbc3(
    pif_ram: &[u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
    elapsed_time: i64,
) {
    let value = pif_ram[data + size - 1];
    if address < 0x2000 {
        cart.ram_enabled = value & 0xf == 0xa;
    } else if address < 0x4000 {
        let bank = value & if cart.rom.len() > 2097152 { 0xff } else { 0x7f };
        cart.rom_bank = bank as u32;
        if cart.rom_bank == 0 {
            cart.rom_bank = 1;
        }
    } else if address < 0x6000 {
        cart.ram_bank = (value & 0xf) as u16;
    } else if address < 0x8000 {
        if cart.cart_type() == CartType::MBC3RamBattRtc && (value & 0x1) != 0 {
            update_rtc_regs(cart, elapsed_time);
            cart.rtc_regs_latch = cart.rtc_regs;
            cart.ram_dirty = true;
        }
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            return;
        }
        if cart.ram_bank < 0x8 {
            let offset = ram_offset(cart.ram_bank, address);
            write_ram(pif_ram, cart, offset, data, size);
        } else if cart.cart_type() == CartType::MBC3RamBattRtc && cart.ram_bank <= 0xc {
            update_rtc_regs(cart, elapsed_time);
            cart.rtc_regs[cart.ram_bank as usize - 0x8] = value;
            cart.ram_dirty = true;
        }
    } else {
        panic!("Unsupported write address {address:x}");
    }
}

fn read_mbc3(
    pif_ram: &mut [u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    if address < 0x4000 {
        read_rom(pif_ram, &cart.rom, rom_offset(0, address), data, size);
    } else if address < 0x8000 {
        read_rom(
            pif_ram,
            &cart.rom,
            rom_offset(cart.rom_bank, address),
            data,
            size,
        );
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            fill(pif_ram, data, size, 0xff);
            return;
        }
        if cart.ram_bank < 0x8 {
            let offset = ram_offset(cart.ram_bank, address);
            read_ram(pif_ram, &cart.ram, offset, data, size);
        } else if cart.cart_type() == CartType::MBC3RamBattRtc && cart.ram_bank <= 0xc {
            let value = cart.rtc_regs_latch[cart.ram_bank as usize - 0x8];
            fill(pif_ram, data, size, value);
        } else {
            fill(pif_ram, data, size, 0xff);
        }
    } else {
        panic!("Unsupported read address {address:x}");
    }
}

fn write_mbc5(
    pif_ram: &[u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    let value = pif_ram[data + size - 1];
    if address < 0x2000 {
        cart.ram_enabled = value & 0xf == 0xa;
    } else if address < 0x3000 {
        cart.rom_bank &= 0xff00;
        cart.rom_bank |= value as u32;
    } else if address < 0x4000 {
        cart.rom_bank &= 0x00ff;
        cart.rom_bank |= ((value & 0x1) as u32) << 8;
    } else if address < 0x6000 {
        cart.ram_bank = (value & 0xf) as u16;
    } else if address < 0xa000 {
        // no MBC5 register here
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            return;
        }
        let offset = ram_offset(cart.ram_bank, address);
        write_ram(pif_ram, cart, offset, data, size);
    } else {
        panic!("Unsupported write address {address:x}");
    }
}

fn read_mbc5(
    pif_ram: &mut [u8],
    cart: &device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    if address < 0x4000 {
        read_rom(pif_ram, &cart.rom, rom_offset(0, address), data, size);
    } else if address < 0x8000 {
        read_rom(
            pif_ram,
            &cart.rom,
            rom_offset(cart.rom_bank, address),
            data,
            size,
        );
    } else if (0xa000..0xc000).contains(&address) {
        if !cart.ram_enabled {
            fill(pif_ram, data, size, 0xff);
            return;
        }
        let offset = ram_offset(cart.ram_bank, address);
        read_ram(pif_ram, &cart.ram, offset, data, size);
    } else {
        panic!("Unsupported read address {address:x}");
    }
}

pub fn read(
    pif_ram: &mut [u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
) {
    if !cart.enabled {
        for i in 0..size {
            pif_ram[data + i] = 0x00;
        }
        return;
    }
    match cart.cart_type() {
        CartType::MBC1RamBatt => read_mbc1(pif_ram, cart, address, data, size),
        CartType::MBC3RamBatt | CartType::MBC3RamBattRtc => {
            read_mbc3(pif_ram, cart, address, data, size)
        }
        CartType::MBC5RamBatt => read_mbc5(pif_ram, cart, address, data, size),
        CartType::Unsupported => panic!("Unsupported cart type"),
    }
}

pub fn write(
    pif_ram: &[u8],
    cart: &mut device::controller::gbcart::GbCart,
    address: u16,
    data: usize,
    size: usize,
    elapsed_time: i64,
) {
    if !cart.enabled {
        return;
    }
    match cart.cart_type() {
        CartType::MBC1RamBatt => write_mbc1(pif_ram, cart, address, data, size),
        CartType::MBC3RamBatt | CartType::MBC3RamBattRtc => {
            write_mbc3(pif_ram, cart, address, data, size, elapsed_time)
        }
        CartType::MBC5RamBatt => write_mbc5(pif_ram, cart, address, data, size),
        CartType::Unsupported => panic!("Unsupported cart type"),
    }
}
