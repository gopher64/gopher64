//! Audio for the core: converts the AI DMA block to interleaved 16-bit stereo and hands it to
//! `cafe::audio`.

use crate::{cafe, device, netplay, ui};

pub fn init(device: &mut device::Device) {
    init_game_audio(device);
}

pub fn update_freq(device: &mut device::Device) {
    cafe::audio::set_rate(device.ai.freq);
}

pub fn reset_game_audio(device: &mut device::Device) {
    device.ui.audio.frequency_ratio = 1.0;
}

pub fn init_game_audio(device: &mut device::Device) {
    device.ui.audio.frequency_ratio = 1.0;
    cafe::audio::start(device.ai.freq);
    cafe::audio::set_volume(device.ui.audio.gain);
}

pub fn close(ui: &mut ui::Ui) {
    close_game_audio(ui);
}

pub fn close_game_audio(_ui: &mut ui::Ui) {
    cafe::audio::stop();
}

pub fn lower_audio_volume(ui: &mut ui::Ui) {
    ui.audio.gain = (ui.audio.gain - 0.05).max(0.0);
    cafe::audio::set_volume(ui.audio.gain);
}

pub fn raise_audio_volume(ui: &mut ui::Ui) {
    ui.audio.gain = (ui.audio.gain + 0.05).min(2.0);
    cafe::audio::set_volume(ui.audio.gain);
}

pub fn play_audio(device: &mut device::Device, dram_addr: usize, length: u64) {
    if netplay::replaying_audio(device.netplay.as_ref()) {
        return;
    }
    let audio = &mut device.ui.audio;
    audio.primary_buffer.resize(length as usize / 2, 0);
    let mut i = 0;
    while i < length as usize / 2 {
        // Left channel
        audio.primary_buffer[i] = *device.rdram.mem.get(dram_addr + (i * 2) + 2).unwrap_or(&0)
            as i16
            | ((*device.rdram.mem.get(dram_addr + (i * 2) + 3).unwrap_or(&0) as i16) << 8);
        // Right channel
        audio.primary_buffer[i + 1] = *device.rdram.mem.get(dram_addr + (i * 2)).unwrap_or(&0)
            as i16
            | ((*device.rdram.mem.get(dram_addr + (i * 2) + 1).unwrap_or(&0) as i16) << 8);
        i += 2;
    }
    cafe::audio::push(&audio.primary_buffer, device.ai.freq);
}
