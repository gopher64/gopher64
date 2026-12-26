use crate::{device, netplay, ui};
use std::io::Read;
use std::io::Write;

#[derive(PartialEq)]
pub enum SaveTypes {
    Eeprom4k,
    Eeprom16k,
    Sram,
    Sram768k,
    Sram1m,
    Flash,
    Mempak,
    Sdcard,
    Romsave,
}

#[derive(Default)]
pub struct Paths {
    pub eep_file_path: std::path::PathBuf,
    pub sra_file_path: std::path::PathBuf,
    pub fla_file_path: std::path::PathBuf,
    pub pak_file_path: std::path::PathBuf,
    pub sdcard_file_path: std::path::PathBuf,
    pub romsave_file_path: std::path::PathBuf,
    pub savestate_file_path: std::path::PathBuf,
}

// the bool indicates whether the save has been written to
// if that is the case, it will be flushed to the disk when the program closes
#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Save {
    pub data: Vec<u8>,
    pub write_pending: bool,
}

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct RomSave {
    #[serde(serialize_with = "crate::savestates::serialize_sorted_map")]
    pub data: rustc_hash::FxHashMap<u32, u8>,
    pub write_pending: bool,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub struct Saves {
    pub eeprom: Save,
    pub sram: Save,
    pub flash: Save,
    pub mempak: Save,
    pub sdcard: Save,
    pub romsave: RomSave,
    pub write_to_disk: bool,
}

impl Save {
    fn copy_from(&mut self, other: &Save) {
        let Save {
            data,
            write_pending,
        } = other;
        self.data.clone_from(data);
        self.write_pending = *write_pending;
    }
}

impl RomSave {
    fn copy_from(&mut self, other: &RomSave) {
        let RomSave {
            data,
            write_pending,
        } = other;
        self.data.clone_from(data);
        self.write_pending = *write_pending;
    }
}

impl Saves {
    /// Copy `other` into `self`, reusing `self`'s buffers. A derived `clone_from` would
    /// allocate new ones on every savestate snapshot/load.
    pub fn copy_from(&mut self, other: &Saves) {
        // Destructure so adding a field forces this to be updated.
        let Saves {
            eeprom,
            sram,
            flash,
            mempak,
            sdcard,
            romsave,
            write_to_disk,
        } = other;
        self.eeprom.copy_from(eeprom);
        self.sram.copy_from(sram);
        self.flash.copy_from(flash);
        self.mempak.copy_from(mempak);
        self.sdcard.copy_from(sdcard);
        self.romsave.copy_from(romsave);
        self.write_to_disk = *write_to_disk;
    }
}

fn get_save_type(rom: &[u8], game_id: &str) -> Vec<SaveTypes> {
    if let Ok(header_type) = std::str::from_utf8(rom[0x3C..0x3E].try_into().unwrap())
        && header_type == "ED"
    {
        let save_type = rom[0x3F] >> 4;
        match save_type {
            0 => return vec![],
            1 => return vec![SaveTypes::Eeprom4k],
            2 => return vec![SaveTypes::Eeprom16k],
            3 => return vec![SaveTypes::Sram],
            4 => return vec![SaveTypes::Sram768k],
            5 => return vec![SaveTypes::Flash],
            6 => return vec![SaveTypes::Sram1m],
            _ => panic!("Unknown save type: {save_type}"),
        }
    }
    match game_id {
        "NB7" | // Banjo-Tooie [Banjo to Kazooie no Daiboken 2 (J)]
        "NGT" | // City Tour GrandPrix - Zen Nihon GT Senshuken
        "NFU" | // Conker's Bad Fur Day
        "NCW" | // Cruis'n World
        "NCZ" | // Custom Robo V2
        "ND6" | // Densha de Go! 64
        "NDO" | // Donkey Kong 64
        "ND2" | // Doraemon 2: Nobita to Hikari no Shinden
        "N3D" | // Doraemon 3: Nobita no Machi SOS!
        "NMX" | // Excitebike 64
        "NGC" | // GT 64: Championship Edition
        "NIM" | // Ide Yosuke no Mahjong Juku
        "NNB" | // Kobe Bryant in NBA Courtside
        "NMV" | // Mario Party 3
        "NM8" | // Mario Tennis
        "NEV" | // Neon Genesis Evangelion
        "NPP" | // Parlor! Pro 64: Pachinko Jikki Simulation Game
        "NUB" | // PD Ultraman Battle Collection 64
        "NPD" | // Perfect Dark
        "NRZ" | // Ridge Racer 64
        "NR7" | // Robot Poncots 64: 7tsu no Umi no Caramel
        "NEP" | // Star Wars Episode I: Racer
        "NYS"   // Yoshi's Story
        => {
            vec![SaveTypes::Eeprom16k]
        }
        "NCC" | // Command & Conquer
        "NDA" | // Derby Stallion 64
        "NAF" | // Doubutsu no Mori
        "NJF" | // Jet Force Gemini [Star Twins (J)]
        "NKJ" | // Ken Griffey Jr.'s Slugfest
        "NZS" | // Legend of Zelda: Majora's Mask [Zelda no Densetsu - Mujura no Kamen (J)]
        "NM6" | // Mega Man 64
        "NCK" | // NBA Courtside 2 featuring Kobe Bryant
        "NMQ" | // Paper Mario
        "NPN" | // Pokemon Puzzle League
        "NPF" | // Pokemon Snap [Pocket Monsters Snap (J)]
        "NPO" | // Pokemon Stadium
        "CP2" | // Pocket Monsters Stadium 2 (J)
        "NP3" | // Pokemon Stadium 2 [Pocket Monsters Stadium - Kin Gin (J)]
        "NRH" | // Rockman Dash - Hagane no Boukenshin (J)
        "NSQ" | // StarCraft 64
        "NT9" | // Tigger's Honey Hunt
        "NW4" | // WWF No Mercy
        "NDP"   // Dinosaur Planet (Unlicensed)
        =>{
            vec![SaveTypes::Flash]
        }
        "CDZ" // Dezaemon 3D
        => {vec![SaveTypes::Sram768k]}
        "NPQ" // Powerpuff Girls: Chemical X Traction
        => {vec![]}
        _ => {
            vec![SaveTypes::Eeprom4k, SaveTypes::Sram]
        }
    }
}

pub fn get_game_crc(rom: &[u8]) -> String {
    let crc1 = format!(
        "{:08X}",
        u32::from_be_bytes(rom[0x10..0x14].try_into().unwrap())
    );
    let crc2 = format!(
        "{:08X}",
        u32::from_be_bytes(rom[0x14..0x18].try_into().unwrap())
    );
    let country_code = format!("{:02X}", &rom[0x3E]);

    format!("{crc1}-{crc2}-C:{country_code}")
}

pub fn get_game_name(rom: &[u8]) -> String {
    let header_value = std::str::from_utf8(&rom[0x20..0x34]);
    if let Ok(header_value) = header_value {
        let re = regex::Regex::new(r"[^a-zA-Z0-9_ -]").unwrap();
        re.replace_all(header_value, "").trim().replace('\0', "")
    } else {
        String::new()
    }
}

pub fn init(ui: &mut ui::Ui, rom: &[u8]) {
    ui.storage.save_type = get_save_type(rom, &ui.game_id);

    let saves_path = ui.dirs.data_dir.join("saves");

    let states_path = ui.dirs.data_dir.join("states");

    let game_name = get_game_name(rom);

    let prefix = if game_name.is_empty() {
        &ui.game_id
    } else {
        &game_name
    };

    ui.storage.paths.eep_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .eep_file_path
        .push(format!("{}-{}.eep", prefix, ui.game_hash));

    ui.storage.paths.sra_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .sra_file_path
        .push(format!("{}-{}.sra", prefix, ui.game_hash));

    ui.storage.paths.fla_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .fla_file_path
        .push(format!("{}-{}.fla", prefix, ui.game_hash));

    ui.storage.paths.pak_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .pak_file_path
        .push(format!("{}-{}.mpk", prefix, ui.game_hash));

    ui.storage.paths.sdcard_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .sdcard_file_path
        .push(format!("{}-{}.img", prefix, ui.game_hash));

    ui.storage.paths.romsave_file_path.clone_from(&saves_path);
    ui.storage
        .paths
        .romsave_file_path
        .push(format!("{}-{}.romsave", prefix, ui.game_hash));

    ui.storage
        .paths
        .savestate_file_path
        .clone_from(&states_path);
    ui.storage.paths.savestate_file_path.push(format!(
        "{}-{}.state{}",
        prefix, ui.game_hash, ui.storage.save_state_slot
    ));
}

pub fn load_saves(ui: &mut ui::Ui, netplay: &mut Option<netplay::Netplay>, cic_seed: u8) {
    if netplay.is_none() || netplay.as_ref().unwrap().player_number == 0 {
        let eep = std::fs::read(&ui.storage.paths.eep_file_path);
        if let Ok(eep) = eep {
            ui.storage.saves.eeprom.data = eep;
        }
        let sra = std::fs::read(&ui.storage.paths.sra_file_path);
        if let Ok(sra) = sra {
            ui.storage.saves.sram.data = sra;
        }
        let fla = std::fs::read(&ui.storage.paths.fla_file_path);
        if let Ok(fla) = fla {
            ui.storage.saves.flash.data = fla;
        }
        let mempak = std::fs::read(&ui.storage.paths.pak_file_path);
        if let Ok(mempak) = mempak {
            ui.storage.saves.mempak.data = mempak;
        }
        let sdcard = std::fs::read(&ui.storage.paths.sdcard_file_path);
        if let Ok(sdcard) = sdcard {
            ui.storage.saves.sdcard.data = sdcard;
        }
        let romsave = std::fs::read(&ui.storage.paths.romsave_file_path);
        if device::cart::rom::romsave_persists(cic_seed)
            && let Ok(romsave) = romsave
            && let Ok(romsave_data) = postcard::from_bytes(romsave.as_ref())
        {
            ui.storage.saves.romsave.data = romsave_data;
        }
    }

    if netplay.is_some() {
        if netplay.as_ref().unwrap().player_number == 0 {
            netplay::send_save(
                netplay.as_mut().unwrap(),
                "eep",
                &ui.storage.saves.eeprom.data,
            );
            netplay::send_save(
                netplay.as_mut().unwrap(),
                "sra",
                &ui.storage.saves.sram.data,
            );
            netplay::send_save(
                netplay.as_mut().unwrap(),
                "fla",
                &ui.storage.saves.flash.data,
            );
            netplay::send_save(
                netplay.as_mut().unwrap(),
                "mpk",
                &ui.storage.saves.mempak.data,
            );

            let mut compressed_sd = Vec::new();
            if !ui.storage.saves.sdcard.data.is_empty()
                && let Ok(file_data) = compress_file(&[(&ui.storage.saves.sdcard.data, "save")])
            {
                compressed_sd = file_data;
            }
            netplay::send_save(netplay.as_mut().unwrap(), "img", &compressed_sd);

            let mut compressed_romsave = Vec::new();
            if !ui.storage.saves.romsave.data.is_empty()
                && let Ok(file_data) = postcard::to_stdvec(&ui.storage.saves.romsave.data)
                && let Ok(compressed_file_data) = compress_file(&[(&file_data, "save")])
            {
                compressed_romsave = compressed_file_data;
            }
            netplay::send_save(netplay.as_mut().unwrap(), "rom", &compressed_romsave);
        } else {
            netplay::receive_save(
                netplay.as_mut().unwrap(),
                "eep",
                &mut ui.storage.saves.eeprom.data,
            );
            netplay::receive_save(
                netplay.as_mut().unwrap(),
                "sra",
                &mut ui.storage.saves.sram.data,
            );
            netplay::receive_save(
                netplay.as_mut().unwrap(),
                "fla",
                &mut ui.storage.saves.flash.data,
            );
            netplay::receive_save(
                netplay.as_mut().unwrap(),
                "mpk",
                &mut ui.storage.saves.mempak.data,
            );

            let mut compressed_sd = Vec::new();
            netplay::receive_save(netplay.as_mut().unwrap(), "img", &mut compressed_sd);
            if !compressed_sd.is_empty()
                && let Ok(file_data) = decompress_file(&compressed_sd, "save")
            {
                ui.storage.saves.sdcard.data = file_data;
            }

            let mut compressed_romsave = Vec::new();
            netplay::receive_save(netplay.as_mut().unwrap(), "rom", &mut compressed_romsave);
            if !compressed_romsave.is_empty()
                && let Ok(romsave_bytes) = decompress_file(&compressed_romsave, "save")
                && let Ok(romsave_data) = postcard::from_bytes(&romsave_bytes)
            {
                ui.storage.saves.romsave.data = romsave_data;
            }
        }
    }
}

pub fn format_saves(device: &mut device::Device) {
    device::cart::format_eeprom(device);
    device::cart::sram::format_sram(device);
    device::cart::sram::format_flash(device);
    device::controller::mempak::format_mempak(device);
}

pub fn decompress_file(input: &[u8], name: &str) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut decompressed_file = Vec::new();
    {
        if let Ok(mut reader) = zip::ZipArchive::new(std::io::Cursor::new(input))
            && let Ok(mut file) = reader.by_name(name)
            && file.read_to_end(&mut decompressed_file).is_ok()
        {
            return Ok(decompressed_file);
        }
    }
    Err(zip::result::ZipError::FileNotFound)
}

pub fn compress_file(data: &[(&[u8], &str)]) -> Result<Vec<u8>, zip::result::ZipError> {
    let mut compressed_file = Vec::new();
    {
        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(&mut compressed_file));
        for item in data {
            if writer
                .start_file(
                    item.1,
                    zip::write::SimpleFileOptions::default()
                        .compression_method(zip::CompressionMethod::Zstd)
                        .compression_level(Some(1)),
                )
                .is_err()
                || writer.write_all(item.0).is_err()
            {
                return Err(zip::result::ZipError::FileNotFound);
            }
        }
    }
    Ok(compressed_file)
}

fn writeback_sdcard(device: &mut device::Device) {
    let length;
    let save_data: &[u8];
    if device.ui.storage.saves.eeprom.write_pending {
        if device
            .ui
            .storage
            .save_type
            .contains(&ui::storage::SaveTypes::Eeprom4k)
        {
            length = 1;
        } else {
            length = 4;
        }
        save_data = device.ui.storage.saves.eeprom.data.as_ref();
        device.ui.storage.saves.eeprom.write_pending = false;
    } else if device.ui.storage.saves.sram.write_pending {
        length = device::cart::sram::sram_size(device) / 512;
        save_data = device.ui.storage.saves.sram.data.as_ref();
        device.ui.storage.saves.sram.write_pending = false;
    } else if device.ui.storage.saves.flash.write_pending {
        length = device::cart::sram::FLASHRAM_SIZE / 512;
        save_data = device.ui.storage.saves.flash.data.as_ref();
        device.ui.storage.saves.flash.write_pending = false;
    } else {
        return;
    }

    for i in 0..length {
        let offset = device.cart.sc64.writeback_sector[i] as usize * 512;
        device.ui.storage.saves.sdcard.data[offset..offset + 512]
            .copy_from_slice(&save_data[i * 512..(i + 1) * 512]);
    }
    device.ui.storage.saves.sdcard.write_pending = true;
}

pub fn write_saves(device: &mut device::Device) {
    // Transfer Pak GB cart RAM is managed outside the N64 save slots.
    // Persist periodically (same 1s save event cadence) so crashes don't lose progress.
    if device.netplay.is_none() {
        for i in 0..4 {
            if device.ui.config.input.transfer_pak[i]
                && !device.ui.config.input.gb_ram_path[i].is_empty()
                && !device.transferpaks[i].cart.ram.is_empty()
            {
                device::controller::gbcart::save(
                    &mut device.transferpaks[i].cart,
                    device.vi.elapsed_time as i64,
                    &device.ui.config.input.gb_ram_path[i],
                );
            }
        }
    }

    if device.netplay.is_none() || device.netplay.as_ref().unwrap().player_number == 0 {
        if device.ui.storage.saves.write_to_disk {
            if device.ui.storage.saves.eeprom.write_pending {
                write_save(&mut device.ui, SaveTypes::Eeprom16k)
            }
            if device.ui.storage.saves.sram.write_pending {
                write_save(&mut device.ui, SaveTypes::Sram)
            }
            if device.ui.storage.saves.flash.write_pending {
                write_save(&mut device.ui, SaveTypes::Flash)
            }
            if device.ui.storage.saves.romsave.write_pending {
                write_save(&mut device.ui, SaveTypes::Romsave)
            }
        } else {
            writeback_sdcard(device)
        }
        if device.ui.storage.saves.mempak.write_pending {
            write_save(&mut device.ui, SaveTypes::Mempak)
        }
        if device.ui.storage.saves.sdcard.write_pending {
            write_save(&mut device.ui, SaveTypes::Sdcard)
        }
    }
}

pub fn save_event(device: &mut device::Device) {
    write_saves(device);
}

pub fn schedule_save(device: &mut device::Device, save_type: SaveTypes) {
    match save_type {
        SaveTypes::Eeprom4k | SaveTypes::Eeprom16k => {
            device.ui.storage.saves.eeprom.write_pending = true;
        }
        SaveTypes::Sram | SaveTypes::Sram768k | SaveTypes::Sram1m => {
            device.ui.storage.saves.sram.write_pending = true;
        }
        SaveTypes::Flash => {
            device.ui.storage.saves.flash.write_pending = true;
        }
        SaveTypes::Mempak => {
            device.ui.storage.saves.mempak.write_pending = true;
        }
        SaveTypes::Sdcard => {
            device.ui.storage.saves.sdcard.write_pending = true;
        }
        SaveTypes::Romsave => {
            if !device::cart::rom::romsave_persists(device.cart.cic_seed) {
                return;
            }
            device.ui.storage.saves.romsave.write_pending = true;
        }
    }
    device::events::create_event(
        device,
        device::events::EVENT_TYPE_SAVE,
        device.cpu.clock_rate, // 1 second
    );
}

fn write_save(ui: &mut ui::Ui, save_type: SaveTypes) {
    let save_path: std::path::PathBuf;
    let save_data: Vec<u8>;
    match save_type {
        SaveTypes::Eeprom4k | SaveTypes::Eeprom16k => {
            save_path = ui.storage.paths.eep_file_path.clone();
            save_data = ui.storage.saves.eeprom.data.clone();
            ui.storage.saves.eeprom.write_pending = false;
        }
        SaveTypes::Sram | SaveTypes::Sram768k | SaveTypes::Sram1m => {
            save_path = ui.storage.paths.sra_file_path.clone();
            save_data = ui.storage.saves.sram.data.clone();
            ui.storage.saves.sram.write_pending = false;
        }
        SaveTypes::Flash => {
            save_path = ui.storage.paths.fla_file_path.clone();
            save_data = ui.storage.saves.flash.data.clone();
            ui.storage.saves.flash.write_pending = false;
        }
        SaveTypes::Mempak => {
            save_path = ui.storage.paths.pak_file_path.clone();
            save_data = ui.storage.saves.mempak.data.clone();
            ui.storage.saves.mempak.write_pending = false;
        }
        SaveTypes::Sdcard => {
            save_path = ui.storage.paths.sdcard_file_path.clone();
            save_data = ui.storage.saves.sdcard.data.clone();
            ui.storage.saves.sdcard.write_pending = false;
        }
        SaveTypes::Romsave => {
            save_path = ui.storage.paths.romsave_file_path.clone();
            ui.storage.saves.romsave.write_pending = false;
            if let Ok(rom_save) = postcard::to_stdvec(&ui.storage.saves.romsave.data) {
                save_data = rom_save;
            } else {
                eprintln!("Error serializing rom save data");
                return;
            };
        }
    }
    tokio::spawn(async move {
        if let Err(e) = tokio::fs::write(save_path, save_data).await {
            eprintln!("Error writing save: {}", e);
        }
    });
}
