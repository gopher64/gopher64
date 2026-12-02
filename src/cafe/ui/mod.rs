//! The `ui` module for the Wii U.
//!
//! The core only talks to the host through `ui::{video, audio, input, storage, ...}`. On desktop
//! those sit on SDL and Vulkan; here the same functions are backed by Cafe OS: `OSScreen` for
//! video (the image comes from the software RDP), VPAD for the controller, AX for audio.
//! `config` and `storage` do not touch the OS beyond `std::fs`, so the upstream files are reused.

pub mod audio;
#[path = "../../ui/config.rs"]
pub mod config;
pub mod input;
pub mod input_profile;
#[path = "../../ui/storage.rs"]
pub mod storage;
pub mod usb;
pub mod video;

use crate::savestates;

pub const APP_ID: &str = "io.github.orenatobr.gopher64.wiiu";

#[derive(Default, Clone)]
pub struct Dirs {
    pub config_dir: std::path::PathBuf,
    pub data_dir: std::path::PathBuf,
    pub cache_dir: std::path::PathBuf,
}

#[derive(Default)]
pub struct Audio {
    pub gain: f32,
    pub frequency_ratio: f64,
    pub primary_buffer: Vec<i16>,
}

#[derive(Default)]
pub struct Input {
    pub controllers: [input::Controllers; 4],
}

#[derive(Default)]
pub struct Storage {
    pub save_type: Vec<storage::SaveTypes>,
    pub paths: storage::Paths,
    pub saves: storage::Saves,
    pub save_state_slot: u32,
}

#[derive(Default)]
pub struct Video {
    pub fullscreen: bool,
    pub widescreen: bool,
    pub fps_tx: Option<tokio::sync::mpsc::UnboundedSender<bool>>,
    pub fps_rx: Option<tokio::sync::mpsc::UnboundedReceiver<bool>>,
    pub vis_tx: Option<tokio::sync::mpsc::UnboundedSender<bool>>,
    pub vis_rx: Option<tokio::sync::mpsc::UnboundedReceiver<bool>>,
}

#[derive(Default)]
pub struct Usb {
    pub usb_tx: Option<tokio::sync::mpsc::UnboundedSender<usb::UsbData>>,
    pub cart_rx: Option<tokio::sync::mpsc::UnboundedReceiver<usb::UsbData>>,
}

#[derive(Clone)]
pub struct GameSettings {
    pub overclock: bool,
    pub disable_expansion_pak: bool,
    pub cheats: rustc_hash::FxHashMap<String, Option<String>>,
    pub load_savestate_slot: Option<u32>,
    pub rng_seed: Option<u64>,
}

pub struct SpeedLimiter {
    pub limit_freq: u64,
    pub limit_freq_check: std::time::Instant,
    pub frame_counter: u64,
    pub enabled: bool,
    pub min_wait_time: std::time::Duration,
    pub next_pace_deadline: Option<std::time::Instant>,
}

impl Default for SpeedLimiter {
    fn default() -> Self {
        Self {
            limit_freq: 2,
            limit_freq_check: std::time::Instant::now(),
            frame_counter: 0,
            enabled: true,
            min_wait_time: std::time::Duration::from_secs(1),
            next_pace_deadline: None,
        }
    }
}

#[derive(Default)]
pub struct Ui {
    pub dirs: Dirs,
    pub config: config::Config,
    pub game_id: String,
    pub game_hash: String,
    pub audio: Audio,
    pub input: Input,
    pub storage: Storage,
    pub video: Video,
    pub usb: Usb,
    pub speed_limiter: SpeedLimiter,
    pub savestate: savestates::Savestate,
}

/// Root of the app on the SD card.
pub const SD_ROOT: &str = "/vol/external01/wiiu/apps/gopher64";

pub fn get_dirs() -> Dirs {
    let root = std::path::Path::new(SD_ROOT);
    Dirs {
        config_dir: root.join("config"),
        data_dir: root.join("data"),
        cache_dir: root.join("cache"),
    }
}

impl Ui {
    pub fn new() -> Ui {
        let (fps_tx, fps_rx) = tokio::sync::mpsc::unbounded_channel();
        let (vis_tx, vis_rx) = tokio::sync::mpsc::unbounded_channel();
        Ui {
            storage: Storage {
                save_state_slot: 0,
                save_type: vec![],
                paths: storage::Paths {
                    eep_file_path: std::path::PathBuf::new(),
                    fla_file_path: std::path::PathBuf::new(),
                    sra_file_path: std::path::PathBuf::new(),
                    pak_file_path: std::path::PathBuf::new(),
                    sdcard_file_path: std::path::PathBuf::new(),
                    romsave_file_path: std::path::PathBuf::new(),
                    savestate_file_path: std::path::PathBuf::new(),
                },
                saves: storage::Saves {
                    write_to_disk: true,
                    eeprom: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    sram: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    flash: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    mempak: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    sdcard: storage::Save {
                        data: Vec::new(),
                        write_pending: false,
                    },
                    romsave: storage::RomSave {
                        data: rustc_hash::FxHashMap::default(),
                        write_pending: false,
                    },
                },
            },
            config: config::Config::new(),
            game_id: String::new(),
            game_hash: String::new(),
            audio: Audio {
                gain: 1.0,
                frequency_ratio: 1.0,
                ..Default::default()
            },
            video: Video {
                fullscreen: false,
                widescreen: false,
                fps_tx: Some(fps_tx),
                fps_rx: Some(fps_rx),
                vis_tx: Some(vis_tx),
                vis_rx: Some(vis_rx),
            },
            usb: Usb {
                usb_tx: None,
                cart_rx: None,
            },
            dirs: get_dirs(),
            speed_limiter: SpeedLimiter::default(),
            savestate: savestates::Savestate::default(),
            ..Default::default()
        }
    }
}
