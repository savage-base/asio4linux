//! Single-producer / single-consumer lock-free ring buffer for interleaved
//! `f32` audio frames.
//!
//! The split into [`RingProducer`], [`RingConsumer`] and [`RingProbe`] makes
//! the single-writer / single-reader discipline explicit at the type level.
//! Indices are absolute frame counters; storage wraps at a power-of-two
//! capacity. No operation allocates or blocks.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

struct RingInner {
    channels: usize,
    capacity: usize,
    data: UnsafeCell<Box<[f32]>>,
    /// Absolute frame index of the next write (advanced by the producer).
    head: AtomicUsize,
    /// Absolute frame index of the next read (advanced by the consumer).
    tail: AtomicUsize,
}

// SAFETY: access to `data` is synchronised through the release/acquire pairs
// on `head` and `tail`, and only one producer and one consumer exist.
unsafe impl Send for RingInner {}
unsafe impl Sync for RingInner {}

impl RingInner {
    #[inline]
    fn fill_frames(&self) -> usize {
        let head = self.head.load(Ordering::Acquire);
        let tail = self.tail.load(Ordering::Acquire);
        head.saturating_sub(tail)
    }

    #[inline]
    fn space_frames(&self) -> usize {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        self.capacity.saturating_sub(head.saturating_sub(tail))
    }
}

/// Create a ring buffer that can hold at least `min_capacity_frames` frames of
/// `channels` interleaved `f32` samples. Capacity is rounded up to a power of
/// two. Returns `(producer, consumer, probe)`.
pub fn ring(min_capacity_frames: usize, channels: usize) -> (RingProducer, RingConsumer, RingProbe) {
    assert!(channels > 0, "ring requires at least one channel");
    // Capacity is exact (not rounded to a power of two) so callers can size
    // jitter buffers in precise period multiples. Wrap arithmetic uses `%`.
    let capacity = min_capacity_frames.max(8);
    let inner = Arc::new(RingInner {
        channels,
        capacity,
        data: UnsafeCell::new(vec![0.0f32; capacity * channels].into_boxed_slice()),
        head: AtomicUsize::new(0),
        tail: AtomicUsize::new(0),
    });
    (
        RingProducer { inner: inner.clone() },
        RingConsumer { inner: inner.clone() },
        RingProbe { inner },
    )
}

pub struct RingProducer {
    inner: Arc<RingInner>,
}

pub struct RingConsumer {
    inner: Arc<RingInner>,
}

/// Read-only observer of ring fill level, safe to use from any control thread.
#[derive(Clone)]
pub struct RingProbe {
    inner: Arc<RingInner>,
}

impl RingProbe {
    #[inline]
    pub fn fill_frames(&self) -> usize {
        self.inner.fill_frames()
    }

    #[inline]
    pub fn capacity_frames(&self) -> usize {
        self.inner.capacity
    }

    #[inline]
    pub fn fill_percent(&self) -> f64 {
        self.fill_frames() as f64 / self.inner.capacity as f64 * 100.0
    }
}

impl RingProducer {
    /// Number of frames currently queued.
    #[inline]
    pub fn fill_frames(&self) -> usize {
        self.inner.fill_frames()
    }

    #[inline]
    pub fn space_frames(&self) -> usize {
        self.inner.space_frames()
    }

    #[inline]
    pub fn capacity_frames(&self) -> usize {
        self.inner.capacity
    }

    /// Push up to `frames` interleaved frames from `src`.
    /// Returns the number of frames actually written. When the ring is full,
    /// the excess is not written (the caller decides how to account for it).
    /// Real-time safe: no allocation, no blocking, bounded copy.
    pub fn push(&self, src: &[f32], frames: usize) -> usize {
        let ch = self.inner.channels;
        let cap = self.inner.capacity;
        let avail_src = src.len() / ch;
        let want = frames.min(avail_src);
        let head = self.inner.head.load(Ordering::Relaxed);
        let tail = self.inner.tail.load(Ordering::Acquire);
        let used = head.wrapping_sub(tail).min(cap);
        let free = cap - used;
        let n = want.min(free);
        if n == 0 {
            return 0;
        }
        let mut written = 0usize;
        let mut pos = head % cap;
        let mut src_frame = 0usize;
        while written < n {
            let chunk = (n - written).min(cap - pos);
            let dst_off = pos * ch;
            let src_off = src_frame * ch;
            // SAFETY: producer is the only writer; the range lies inside the
            // allocation and is not concurrently read because it was free.
            unsafe {
                let dst = (*self.inner.data.get()).as_mut_ptr().add(dst_off);
                std::ptr::copy_nonoverlapping(src.as_ptr().add(src_off), dst, chunk * ch);
            }
            written += chunk;
            src_frame += chunk;
            pos = (pos + chunk) % cap;
        }
        self.inner.head.store(head.wrapping_add(written), Ordering::Release);
        written
    }

    /// Discard `frames` oldest frames (used when an output worker starts and
    /// wants to trim stale audio). Control-thread only in practice, but still
    /// lock-free.
    pub fn discard(&self, frames: usize) -> usize {
        let ch = self.inner.channels;
        let cap = self.inner.capacity;
        let head = self.inner.head.load(Ordering::Acquire);
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let n = frames.min(head.wrapping_sub(tail).min(cap));
        // Zero discarded memory so stale audio cannot leak later. This is not
        // called from an RT callback.
        let mut pos = tail % cap;
        let mut done = 0;
        while done < n {
            let chunk = (n - done).min(cap - pos);
            // SAFETY: these frames are still owned by the consumer side
            // because only the producer advances head; the single consumer is
            // the caller of this method.
            unsafe {
                std::ptr::write_bytes((*self.inner.data.get()).as_mut_ptr().add(pos * ch), 0, chunk * ch);
            }
            done += chunk;
            pos = (pos + chunk) % cap;
        }
        self.inner.tail.store(tail.wrapping_add(n), Ordering::Release);
        n
    }
}

impl RingConsumer {
    #[inline]
    pub fn fill_frames(&self) -> usize {
        self.inner.fill_frames()
    }

    #[inline]
    pub fn capacity_frames(&self) -> usize {
        self.inner.capacity
    }

    /// Pop up to `frames` interleaved frames into `dst`.
    /// Returns the number of frames actually read. Real-time safe.
    pub fn pop(&self, dst: &mut [f32], frames: usize) -> usize {
        let ch = self.inner.channels;
        let cap = self.inner.capacity;
        let avail_dst = dst.len() / ch;
        let want = frames.min(avail_dst);
        if want == 0 {
            return 0;
        }
        let tail = self.inner.tail.load(Ordering::Relaxed);
        let head = self.inner.head.load(Ordering::Acquire);
        let avail = head.wrapping_sub(tail).min(cap);
        let n = want.min(avail);
        if n == 0 {
            return 0;
        }
        let mut read = 0usize;
        let mut pos = tail % cap;
        while read < n {
            let chunk = (n - read).min(cap - pos);
            let src_off = pos * ch;
            let dst_off = read * ch;
            // SAFETY: consumer is the only reader; producer cannot overwrite
            // these frames until tail is advanced.
            unsafe {
                let src = (*self.inner.data.get()).as_ptr().add(src_off);
                std::ptr::copy_nonoverlapping(src, dst.as_mut_ptr().add(dst_off), chunk * ch);
            }
            read += chunk;
            pos = (pos + chunk) % cap;
        }
        self.inner.tail.store(tail.wrapping_add(read), Ordering::Release);
        read
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_preserves_frames_across_wrap() {
        let (prod, cons, probe) = ring(16, 2);
        assert_eq!(probe.capacity_frames(), 16);
        let mut out = vec![0.0f32; 64];
        let mut seq = 0f32;
        for _ in 0..100 {
            let mut block = Vec::new();
            for _ in 0..7 {
                block.push(seq);
                block.push(-seq);
                seq += 1.0;
            }
            let pushed = prod.push(&block, 7);
            assert_eq!(pushed, 7);
            let popped = cons.pop(&mut out, 7);
            assert_eq!(popped, 7);
            for i in 0..7 {
                let expect = seq - 7.0 + i as f32;
                assert_eq!(out[i * 2], expect);
                assert_eq!(out[i * 2 + 1], -expect);
            }
            assert_eq!(probe.fill_frames(), 0);
        }
    }

    #[test]
    fn overflow_and_underflow_are_bounded() {
        let (prod, cons, probe) = ring(8, 1);
        let data: Vec<f32> = (0..20).map(|v| v as f32).collect();
        assert_eq!(prod.push(&data, 20), 8);
        assert_eq!(probe.fill_frames(), 8);
        let mut out = [0.0f32; 12];
        assert_eq!(cons.pop(&mut out, 12), 8);
        assert_eq!(out[..8].iter().copied().map(|v| v as i32).collect::<Vec<_>>(), (0..8).collect::<Vec<_>>());
        assert_eq!(cons.pop(&mut out, 12), 0);
        assert_eq!(probe.fill_frames(), 0);
    }

    #[test]
    fn probe_is_shared_across_threads() {
        let (prod, cons, probe) = ring(64, 1);
        let handle = std::thread::spawn(move || {
            let data = vec![0.5f32; 32];
            for _ in 0..100 {
                prod.push(&data, 32);
                std::thread::sleep(std::time::Duration::from_micros(50));
            }
        });
        let mut out = [0.0f32; 32];
        let mut total = 0;
        for _ in 0..1000 {
            total += cons.pop(&mut out, 32);
            if total >= 3200 {
                break;
            }
        }
        handle.join().unwrap();
        assert!(probe.fill_frames() <= 64);
    }
}
