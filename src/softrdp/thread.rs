//! Draws on a second thread.
//!
//! The thread that emulates the CPU reads each command list, keeps the busy-time model and the
//! registers up to date (everything the DP interrupt depends on), and hands the command words to
//! a worker that does the drawing. The two meet in `barrier`: any access to RDRAM by the emulated
//! machine that could touch what the worker is still reading or writing waits until it is done.
//!
//! The worker owns the full RDP state (texture memory included). The front keeps only the
//! registers, so a saved state has to ask the worker for its copy.
//!
//! There is one barrier for the whole process, so only one `SoftRdp` can run threaded at a time.

use super::cmd;
use super::mem::Rdram;
use super::state::State;
use super::{Frame, vi};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Condvar, Mutex};
use std::thread::JoinHandle;

/// Largest number of separate RDRAM ranges tracked for one batch.
const SLOTS: usize = 10;

/// RDRAM ranges `[lo, hi)` that a batch of commands may read or write.
#[derive(Clone, Copy)]
pub struct Ranges {
    slot: [(u32, u32); SLOTS],
    len: usize,
    /// How many slots may be used (the default is all of them).
    limit: usize,
}

impl Default for Ranges {
    fn default() -> Self {
        Self {
            slot: [(0, 0); SLOTS],
            len: 0,
            limit: SLOTS,
        }
    }
}

impl Ranges {
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Adds a range. One that overlaps a stored range grows it; when all slots are taken the new
    /// range goes into the slot it makes grow the least, which only makes that slot larger.
    pub fn add(&mut self, lo: u32, hi: u32) {
        let (mut lo, mut hi) = (lo & 0xFF_FFFF, hi);
        if hi <= lo || hi > 0x100_0000 {
            // A range that runs past the top of the address space comes back at the start of
            // RDRAM, which an absolute range cannot say: assume everything.
            lo = 0;
            hi = 0x100_0000;
        }
        for s in &mut self.slot[..self.len] {
            if lo < s.1 && s.0 < hi {
                s.0 = s.0.min(lo);
                s.1 = s.1.max(hi);
                return;
            }
        }
        if self.len < self.limit.min(SLOTS) {
            self.slot[self.len] = (lo, hi);
            self.len += 1;
        } else if let Some(s) = self.slot[..self.len]
            .iter_mut()
            .min_by_key(|s| s.0.min(lo).abs_diff(s.1.max(hi)) - (s.1 - s.0))
        {
            s.0 = s.0.min(lo);
            s.1 = s.1.max(hi);
        }
    }

    fn iter(&self) -> impl Iterator<Item = (u32, u32)> + '_ {
        self.slot[..self.len].iter().copied()
    }
}

// ---- the barrier ---------------------------------------------------------------------------

/// Batches handed to the worker so far, and batches it has finished. They wrap around, which is
/// why they are compared with `reached`; the PowerPC target has no 64-bit atomics.
static SENT: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
/// Whether a threaded `SoftRdp` owns the barrier.
static IN_USE: AtomicBool = AtomicBool::new(false);
/// The ranges that unfinished batches may touch, as `[lo0, hi0, lo1, hi1, ...]`.
static RANGE: [AtomicU32; 2 * SLOTS] = [const { AtomicU32::new(0) }; 2 * SLOTS];
/// The ranges of each unfinished batch, so an access waits only for the last batch that touches
/// it and not for everything in flight. `RING_ID[k]` is the batch that owns slot `k`.
const RING: usize = 32;
const PER_BATCH: usize = 4;
static RING_ID: [AtomicU32; RING] = [const { AtomicU32::new(0) }; RING];
static RING_RANGE: [AtomicU32; RING * 2 * PER_BATCH] =
    [const { AtomicU32::new(0) }; RING * 2 * PER_BATCH];

/// The most recent finished scanout, taken by the main thread without waiting.
static LATEST: Mutex<Option<Frame>> = Mutex::new(None);
static WAIT: Mutex<()> = Mutex::new(());
static WAKE: Condvar = Condvar::new();

/// Whether the worker has finished batch `id`.
fn reached(id: u32) -> bool {
    (DONE.load(Ordering::Acquire).wrapping_sub(id) as i32) >= 0
}

fn wait_for(id: u32) {
    if reached(id) {
        return;
    }
    let mut guard = WAIT.lock().unwrap();
    while !reached(id) {
        guard = WAKE.wait(guard).unwrap();
    }
}

/// Blocks until the worker has finished everything handed to it.
pub fn wait_idle() {
    wait_for(SENT.load(Ordering::Relaxed));
}

fn overlaps(address: u32, length: u32) -> bool {
    let lo = address & 0xFF_FFFF;
    let hi = lo.saturating_add(length.max(1));
    RANGE.chunks(2).any(|r| {
        let (a, b) = (r[0].load(Ordering::Relaxed), r[1].load(Ordering::Relaxed));
        a < b && lo < b && a < hi
    })
}

/// Called before the emulated machine touches RDRAM `[address, address + length)`, whether it
/// reads or writes. Costs one atomic load when the worker is idle.
#[inline]
pub fn before_access(address: u32, length: u32) {
    let sent = SENT.load(Ordering::Relaxed);
    let done = DONE.load(Ordering::Acquire);
    if sent == done {
        return;
    }
    if !overlaps(address, length) {
        return;
    }
    // Something in flight may touch it: wait for the last batch that does.
    let lo = address & 0xFF_FFFF;
    let hi = lo.saturating_add(length.max(1));
    let pending = sent.wrapping_sub(done) as usize;
    if pending <= RING {
        for k in 0..pending {
            let id = sent.wrapping_sub(k as u32);
            let slot = id as usize % RING;
            if RING_ID[slot].load(Ordering::Relaxed) != id {
                break;
            }
            let hit = RING_RANGE[slot * 2 * PER_BATCH..(slot + 1) * 2 * PER_BATCH]
                .chunks(2)
                .any(|r| {
                    let (a, b) = (r[0].load(Ordering::Relaxed), r[1].load(Ordering::Relaxed));
                    a < b && lo < b && a < hi
                });
            if hit {
                wait_for(id);
                return;
            }
        }
        if (0..pending).all(|k| {
            let id = sent.wrapping_sub(k as u32);
            RING_ID[id as usize % RING].load(Ordering::Relaxed) == id
        }) {
            // Every pending batch was checked and none touches it: the union was too wide.
            return;
        }
    }
    wait_idle();
}

// ---- the worker ----------------------------------------------------------------------------

struct SendPtr(*mut u8);
// SAFETY: the pointer is RDRAM, which outlives the worker and is shared on purpose; `barrier`
// keeps the two threads from using the same bytes at the same time.
unsafe impl Send for SendPtr {}

enum Msg {
    /// Scan the frame buffer out with these VI registers, after everything queued before it.
    Scanout {
        vi: [u32; 14],
        pal: bool,
    },
    Batch {
        words: Vec<u32>,
        skip_draw: bool,
    },
    GetState(Sender<Box<State>>),
    SetState(Box<State>),
    Stop,
}

pub struct Worker {
    tx: Sender<Msg>,
    handle: Option<JoinHandle<()>>,
    sent: u32,
}

fn run(rx: Receiver<Msg>, rdram: SendPtr, rdram_size: usize) {
    let mut st = State::default();
    let mut finished = 0u32;
    let mut frame = Frame::default();
    while let Ok(msg) = rx.recv() {
        match msg {
            Msg::Batch { words, skip_draw } => {
                st.skip_draw = skip_draw;
                // SAFETY: see `SendPtr`.
                let mut ram =
                    Rdram::new(unsafe { std::slice::from_raw_parts_mut(rdram.0, rdram_size) });
                let mut index = 0;
                while index < words.len() {
                    let op = ((words[index] >> 24) & 63) as usize;
                    let n = 2 * cmd::cmd_len(op);
                    cmd::execute(&mut st, &mut ram, op as u32, &words[index..index + n]);
                    index += n;
                }
                finished = finished.wrapping_add(1);
                DONE.store(finished, Ordering::Release);
                let _guard = WAIT.lock().unwrap();
                WAKE.notify_all();
            }
            Msg::Scanout { vi: regs, pal } => {
                // SAFETY: see `SendPtr`.
                let ram =
                    Rdram::new(unsafe { std::slice::from_raw_parts_mut(rdram.0, rdram_size) });
                vi::render(&regs, &ram, pal, &mut frame);
                *LATEST.lock().unwrap() = Some(frame.clone());
                finished = finished.wrapping_add(1);
                DONE.store(finished, Ordering::Release);
                let _guard = WAIT.lock().unwrap();
                WAKE.notify_all();
            }
            Msg::GetState(reply) => {
                let _ = reply.send(Box::new(st.clone()));
            }
            Msg::SetState(new) => st = *new,
            Msg::Stop => break,
        }
    }
}

impl Worker {
    /// Starts the worker, or returns `None` when another threaded RDP already owns the barrier.
    ///
    /// # Safety
    /// `rdram` must point to `size` bytes that stay valid until the worker is dropped.
    pub unsafe fn start(rdram: *mut u8, size: usize) -> Option<Self> {
        if IN_USE.swap(true, Ordering::AcqRel) {
            return None;
        }
        SENT.store(0, Ordering::Relaxed);
        DONE.store(0, Ordering::Relaxed);
        for r in &RANGE {
            r.store(0, Ordering::Relaxed);
        }
        let (tx, rx) = channel();
        let ptr = SendPtr(rdram);
        let handle = std::thread::Builder::new()
            .name("softrdp".into())
            .spawn(move || run(rx, ptr, size))
            .ok()?;
        Some(Self {
            tx,
            handle: Some(handle),
            sent: 0,
        })
    }

    /// Queues a batch. `ranges` are the RDRAM ranges it may touch.
    pub fn submit(&mut self, words: Vec<u32>, ranges: &Ranges, skip_draw: bool) {
        self.publish(ranges);
        self.sent = self.sent.wrapping_add(1);
        Self::record(self.sent, ranges);
        SENT.store(self.sent, Ordering::Release);
        let _ = self.tx.send(Msg::Batch { words, skip_draw });
    }

    /// Records the ranges of batch number `id` for `before_access`.
    fn record(id: u32, ranges: &Ranges) {
        let slot = id as usize % RING;
        let mut small = Ranges {
            limit: PER_BATCH,
            ..Ranges::default()
        };
        for (lo, hi) in ranges.iter() {
            small.add(lo, hi);
        }
        RING_ID[slot].store(0, Ordering::Relaxed);
        for (k, pair) in RING_RANGE[slot * 2 * PER_BATCH..(slot + 1) * 2 * PER_BATCH]
            .chunks(2)
            .enumerate()
        {
            let (lo, hi) = small
                .slot
                .get(k)
                .copied()
                .filter(|_| k < small.len)
                .unwrap_or((0, 0));
            pair[0].store(lo, Ordering::Relaxed);
            pair[1].store(hi, Ordering::Relaxed);
        }
        RING_ID[slot].store(id, Ordering::Relaxed);
    }

    /// Makes `ranges` part of what the emulated machine has to wait for, before the work that
    /// uses them is queued, so no access can slip in between.
    fn publish(&mut self, ranges: &Ranges) {
        if SENT.load(Ordering::Relaxed) == DONE.load(Ordering::Acquire) {
            // Nothing in flight: forget the old ranges.
            for r in &RANGE {
                r.store(0, Ordering::Relaxed);
            }
        }
        // Publish the ranges before the batch, so no access can slip in between. A range that
        // overlaps one already published grows it, so the same colour and Z image sent with every
        // batch keeps taking one slot each.
        for (lo, hi) in ranges.iter() {
            let mut placed = false;
            for r in RANGE.chunks(2) {
                let (a, b) = (r[0].load(Ordering::Relaxed), r[1].load(Ordering::Relaxed));
                if a < b && lo < b && a < hi {
                    r[0].store(a.min(lo), Ordering::Relaxed);
                    r[1].store(b.max(hi), Ordering::Relaxed);
                    placed = true;
                    break;
                }
            }
            if placed {
                continue;
            }
            let free = RANGE
                .chunks(2)
                .position(|r| r[0].load(Ordering::Relaxed) >= r[1].load(Ordering::Relaxed));
            if let Some(i) = free {
                RANGE[2 * i].store(lo, Ordering::Relaxed);
                RANGE[2 * i + 1].store(hi, Ordering::Relaxed);
                continue;
            }
            // All slots taken: widen the one that grows the least.
            let best = RANGE.chunks(2).min_by_key(|r| {
                let (a, b) = (r[0].load(Ordering::Relaxed), r[1].load(Ordering::Relaxed));
                a.min(lo).abs_diff(b.max(hi)) - (b - a)
            });
            if let Some(r) = best {
                let (a, b) = (r[0].load(Ordering::Relaxed), r[1].load(Ordering::Relaxed));
                r[0].store(a.min(lo), Ordering::Relaxed);
                r[1].store(b.max(hi), Ordering::Relaxed);
            }
        }
    }

    /// Queues a scanout of the frame buffer behind everything already queued. `read` is the RDRAM
    /// it reads: the emulated machine must not change it before the scanout has run.
    pub fn scanout(&mut self, regs: [u32; 14], pal: bool, read: (u32, u32)) {
        let mut ranges = Ranges::default();
        ranges.add(read.0, read.1);
        self.publish(&ranges);
        self.sent = self.sent.wrapping_add(1);
        Self::record(self.sent, &ranges);
        SENT.store(self.sent, Ordering::Release);
        let _ = self.tx.send(Msg::Scanout { vi: regs, pal });
    }

    /// The newest finished scanout, if one finished since the last call. Never waits.
    pub fn take_frame(&mut self) -> Option<Frame> {
        LATEST.lock().unwrap().take()
    }

    /// Waits for the worker, then returns a copy of its state.
    pub fn state(&mut self) -> Option<Box<State>> {
        wait_idle();
        let (reply, answer) = channel();
        self.tx.send(Msg::GetState(reply)).ok()?;
        answer.recv().ok()
    }

    pub fn set_state(&mut self, state: Box<State>) {
        wait_idle();
        let _ = self.tx.send(Msg::SetState(state));
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.tx.send(Msg::Stop);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
        SENT.store(0, Ordering::Relaxed);
        DONE.store(0, Ordering::Relaxed);
        IN_USE.store(false, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlapping_ranges_merge_and_neighbours_do_not() {
        let mut r = Ranges::default();
        r.add(100, 200);
        r.add(150, 300);
        r.add(300, 400); // only touches: stays separate
        let got: Vec<_> = r.iter().collect();
        assert_eq!(got, vec![(100, 300), (300, 400)]);
    }

    #[test]
    fn a_full_set_grows_the_slot_that_grows_the_least() {
        let mut r = Ranges {
            limit: 2,
            ..Ranges::default()
        };
        r.add(0, 10);
        r.add(1000, 1010);
        r.add(1020, 1030); // closer to the second range than to the first
        let got: Vec<_> = r.iter().collect();
        assert_eq!(got, vec![(0, 10), (1000, 1030)]);
    }

    #[test]
    fn a_wrapped_range_means_everything() {
        let mut r = Ranges::default();
        r.add(0x00FF_FFF0, 0x0100_0100);
        assert_eq!(r.iter().next(), Some((0, 0x100_0000)));
    }
}
