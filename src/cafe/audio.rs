//! Audio output for Cafe OS through AX.
//!
//! The core hands over interleaved 16-bit stereo blocks at the game's sample rate (usually 32 kHz).
//! AX voices are mono, so the left and right channels each get a voice that loops over a ring
//! buffer. `push` writes ahead of the playback position, which AX reports, and resamples to 48 kHz
//! with the voice's source ratio. If the game falls behind the ring is refilled with a short run of
//! silence, and if it runs ahead the extra samples are dropped, so latency stays bounded.

use cafe_sys::coreinit::cache;
use cafe_sys::sndcore2::{
    self,
    device::DeviceType,
    voice::{
        self, DeviceBusMixData, DeviceMixData, Format, Loop, Offsets, Priority, SrcType, State,
        VeData, Voice,
    },
};
use std::alloc::{Layout, alloc_zeroed};
use std::sync::Mutex;

/// Samples per channel in the ring (a power of two). About 340 ms at 48 kHz.
const RING: usize = 16384;
/// Samples written ahead of the playback position after an underrun.
const PREFILL: usize = 2048;
/// Most samples allowed in flight before incoming audio is dropped.
const MAX_BUFFERED: usize = RING * 3 / 4;
/// AX renders at 48 kHz.
const AX_RATE: f32 = 48_000.0;
/// `VeData.volume` value for unity gain.
const UNITY: f32 = 32768.0;

struct Channel {
    voice: *mut Voice,
    ring: *mut i16,
}

struct Output {
    left: Channel,
    right: Channel,
    write: usize,
    rate: u64,
    primed: bool,
}

// The raw pointers are only used while holding the mutex.
unsafe impl Send for Output {}

static OUTPUT: Mutex<Option<Output>> = Mutex::new(None);
static INIT: std::sync::Once = std::sync::Once::new();

fn make_channel(right: bool) -> Option<Channel> {
    // SAFETY: AX was initialised by `start`; the ring is zeroed, 64 byte aligned (a DMA requirement)
    // and lives until `stop` frees the voice.
    unsafe {
        let layout = Layout::from_size_align(RING * 2, 64).ok()?;
        let ring = alloc_zeroed(layout).cast::<i16>();
        if ring.is_null() {
            return None;
        }
        cache::dc_flush_range(ring.cast(), (RING * 2) as u32);

        let voice = voice::acquire(Priority(25), None, core::ptr::null_mut());
        if voice.is_null() {
            return None;
        }
        voice::begin(voice);
        voice::set_type(voice, voice::Type::Normal);
        voice::set_ve(
            voice,
            &VeData {
                volume: UNITY as u16,
                delta: 0,
            },
        );
        let offsets = Offsets {
            format: Format::PCM16,
            loop_flag: Loop::ENABLED,
            loop_offset: 0,
            end_offset: (RING - 1) as u32,
            current_offset: 0,
            data: ring.cast_const().cast(),
        };
        voice::set_offsets(voice, &offsets);
        voice::set_src_type(voice, SrcType::Linear);
        voice::set_src_ratio(voice, 32_000.0 / AX_RATE);

        // Channel 0 is front left and 1 is front right on both the TV and the GamePad.
        let mut mix = [DeviceMixData {
            bus: [DeviceBusMixData {
                volume: 0,
                delta: 0,
            }; 4],
        }; 6];
        mix[usize::from(right)].bus[0].volume = UNITY as u16;
        voice::set_device_mix(voice, DeviceType::Tv, 0, mix.as_ptr());
        voice::set_device_mix(voice, DeviceType::Drc, 0, mix.as_ptr());
        voice::set_state(voice, State::PLAYING);
        voice::end(voice);
        Some(Channel { voice, ring })
    }
}

/// Starts the two voices. Safe to call again: it replaces the previous output.
pub fn start(rate: u64) {
    stop();
    INIT.call_once(|| {
        let params = sndcore2::InitParams {
            renderer: sndcore2::InitRenderer::KHZ_48,
            frame_size: 0,
            pipeline: sndcore2::InitPipeline::SINGLE,
        };
        // SAFETY: first and only AX initialisation of the process. AXInitWithParams returns nothing
        // (the binding declares a status that is just a stale register), so ask AX instead.
        let ready = unsafe {
            let _ = sndcore2::init_with_params(&params);
            sndcore2::is_init() != cafe_sys::ffi::FALSE
        };
        if !ready {
            println!("audio: AX did not initialise");
        }
    });
    let (Some(left), Some(right)) = (make_channel(false), make_channel(true)) else {
        println!("audio: could not acquire AX voices");
        return;
    };
    *OUTPUT.lock().unwrap() = Some(Output {
        left,
        right,
        write: 0,
        rate,
        primed: false,
    });
    set_rate(rate);
}

/// Frees the voices.
pub fn stop() {
    if let Some(output) = OUTPUT.lock().unwrap().take() {
        // SAFETY: the voices were acquired by `make_channel` and are not used after this.
        unsafe {
            voice::set_state(output.left.voice, State::STOPPED);
            voice::set_state(output.right.voice, State::STOPPED);
            voice::free(output.left.voice);
            voice::free(output.right.voice);
        }
    }
}

/// Changes the playback rate (the game reprograms the audio DAC while running).
pub fn set_rate(rate: u64) {
    let mut guard = OUTPUT.lock().unwrap();
    let Some(output) = guard.as_mut() else {
        return;
    };
    output.rate = rate;
    let ratio = (rate as f32 / AX_RATE).clamp(0.05, 1.9);
    // SAFETY: the voices are live while the output exists.
    unsafe {
        for channel in [&output.left, &output.right] {
            voice::begin(channel.voice);
            voice::set_src_ratio(channel.voice, ratio);
            voice::end(channel.voice);
        }
    }
}

/// Master volume, 0.0 to 2.0.
pub fn set_volume(gain: f32) {
    let guard = OUTPUT.lock().unwrap();
    let Some(output) = guard.as_ref() else {
        return;
    };
    let ve = VeData {
        volume: (gain.clamp(0.0, 1.99) * UNITY) as u16,
        delta: 0,
    };
    // SAFETY: the voices are live while the output exists.
    unsafe {
        for channel in [&output.left, &output.right] {
            voice::begin(channel.voice);
            voice::set_ve(channel.voice, &ve);
            voice::end(channel.voice);
        }
    }
}

fn play_position(channel: &Channel) -> usize {
    let mut offsets = core::mem::MaybeUninit::<Offsets>::zeroed();
    // SAFETY: the voice is live; AX fills `offsets`.
    unsafe {
        voice::get_offsets(channel.voice, offsets.as_mut_ptr());
        offsets.assume_init().current_offset as usize % RING
    }
}

/// Queues `samples` (interleaved L/R) for playback at `frequency` Hz.
pub fn push(samples: &[i16], frequency: u64) {
    let mut guard = OUTPUT.lock().unwrap();
    let Some(output) = guard.as_mut() else {
        return;
    };
    if frequency != output.rate {
        drop(guard);
        set_rate(frequency);
        guard = OUTPUT.lock().unwrap();
    }
    let Some(output) = guard.as_mut() else {
        return;
    };

    let frames = samples.len() / 2;
    let play = play_position(&output.left);
    let buffered = (output.write + RING - play) % RING;
    if !output.primed || buffered == 0 {
        // first block, or playback caught up: restart a little ahead of the playhead
        output.write = (play + PREFILL) % RING;
        output.primed = true;
    } else if buffered + frames > MAX_BUFFERED {
        return;
    }

    // SAFETY: both rings hold RING samples and every index is reduced modulo RING.
    unsafe {
        for i in 0..frames {
            let at = (output.write + i) % RING;
            *output.left.ring.add(at) = samples[2 * i];
            *output.right.ring.add(at) = samples[2 * i + 1];
        }
        for channel in [&output.left, &output.right] {
            cache::dc_flush_range(channel.ring.cast(), (RING * 2) as u32);
        }
    }
    output.write = (output.write + frames) % RING;
}
