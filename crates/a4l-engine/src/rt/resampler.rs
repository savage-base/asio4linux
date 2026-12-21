//! Adaptive clock-drift resampling built on Rubato's windowed-sinc
//! asynchronous resamplers.
//!
//! Two independent hardware clocks never run at exactly the same rate. When
//! devices on different clock domains are aggregated, a slow control loop
//! observes the fill level of each asynchronous ring buffer and nudges the
//! resampling ratio by a few ppm to keep the ring centred. The ratio is
//! bounded by `SyncSettings::max_drift_ppm`; if the real clock difference
//! exceeds that range the controller saturates and reports the stream as
//! unlocked/unstable instead of pretending the aggregation is healthy.

use crate::rt::ring::RingConsumer;
use rubato::{
    Resampler, SincFixedIn, SincFixedOut, SincInterpolationParameters, SincInterpolationType, WindowFunction,
};

fn sinc_parameters(quality: crate::config::ResamplerQuality) -> SincInterpolationParameters {
    use crate::config::ResamplerQuality::*;
    let (sinc_len, f_cutoff, oversampling_factor, interpolation) = match quality {
        Fast => (64, 0.90, 128, SincInterpolationType::Linear),
        Balanced => (128, 0.92, 128, SincInterpolationType::Cubic),
        High => (256, 0.95, 256, SincInterpolationType::Cubic),
    };
    SincInterpolationParameters {
        sinc_len,
        f_cutoff,
        oversampling_factor,
        interpolation,
        window: WindowFunction::BlackmanHarris2,
    }
}

/// Closed-loop clock drift controller.
///
/// `error = (fill - target) / target`. The returned ratio is `1 - correction`,
/// where `correction` is clamped to ±`max_ppm` ppm. For both SincFixedOut
/// (input streams) and SincFixedIn (output streams), a positive correction
/// means the ring is too full and must be drained faster.
#[derive(Debug, Clone)]
pub struct DriftController {
    target_fill: f64,
    max_correction: f64,
    integral: f64,
    ratio: f64,
    kp: f64,
    ki: f64,
    locked_time: f64,
    unstable_time: f64,
    locked: bool,
    unstable: bool,
    /// False until the ring has first been brought near its target. While
    /// acquiring, a wider transient correction range is allowed so startup
    /// fill offsets are removed in about a second instead of many seconds.
    acquired: bool,
    last_error: f64,
}

impl DriftController {
    pub fn new(target_fill_frames: f64, max_drift_ppm: u32, block_secs: f64) -> Self {
        let max_ppm = max_drift_ppm.clamp(50, 5000) as f64;
        // Scale the proportional gain with block duration so the loop behaves
        // consistently at 16 and 2048 frame periods.
        let kp = (0.06 * (0.005 / block_secs.max(0.0005)).clamp(0.5, 4.0)).clamp(0.02, 0.25);
        let ki = 0.12;
        Self {
            target_fill: target_fill_frames.max(1.0),
            max_correction: max_ppm * 1e-6,
            integral: 0.0,
            ratio: 1.0,
            kp,
            ki,
            locked_time: 0.0,
            unstable_time: 0.0,
            locked: false,
            unstable: false,
            acquired: false,
            last_error: 0.0,
        }
    }

    pub fn target_fill(&self) -> f64 {
        self.target_fill
    }

    pub fn ratio(&self) -> f64 {
        self.ratio
    }

    /// Feed the current ring fill (frames) and elapsed time since the previous
    /// update (seconds). Returns the new resampling ratio (output/input).
    pub fn update(&mut self, fill_frames: usize, dt_secs: f64) -> f64 {
        let dt = dt_secs.clamp(0.0005, 0.25);
        let error = (fill_frames as f64 - self.target_fill) / self.target_fill;
        self.last_error = error;

        // Acquisition uses up to 6x the configured drift range as a transient
        // slewing allowance. Once the ring is near its target this boost is
        // removed permanently, so steady-state correction never exceeds the
        // configured ppm limit.
        // A large deviation (startup, or a scheduling hiccup that moved the
        // ring by a period or more) re-enters acquisition so the ring is
        // re-centred quickly before it can hit an empty/full boundary.
        if self.acquired && error.abs() > 0.25 {
            self.acquired = false;
            self.integral = 0.0;
            self.locked_time = 0.0;
        }
        if !self.acquired && error.abs() < 0.06 {
            self.acquired = true;
        }
        let max_step = if self.acquired { self.max_correction } else { self.max_correction * 6.0 };

        let raw = self.kp * error + self.integral;
        let correction = raw.clamp(-max_step, max_step);
        let saturated = raw.abs() > max_step;
        if self.acquired {
            // Integrate only while not pushing further into a limit, and leak
            // slightly so a changed clock relationship is adapted to promptly.
            let pushing_into_limit = saturated && raw.signum() == error.signum();
            if !pushing_into_limit {
                self.integral += self.ki * error * dt * 10.0;
            }
            self.integral *= 1.0 - (0.002 * dt * 10.0).clamp(0.0, 0.2);
            self.integral = self.integral.clamp(-self.max_correction, self.max_correction);
        } else {
            self.integral = 0.0;
        }
        self.ratio = 1.0 - correction;

        if error.abs() < 0.22 {
            self.locked_time += dt;
            self.unstable_time = 0.0;
        } else {
            self.locked_time = 0.0;
        }
        if saturated && error.abs() > 0.25 {
            self.unstable_time += dt;
        } else {
            self.unstable_time = 0.0;
        }
        if self.locked_time > 1.2 {
            self.locked = true;
        }
        if self.unstable_time > 1.5 {
            self.locked = false;
            self.unstable = true;
        } else if self.unstable_time == 0.0 && self.locked {
            self.unstable = false;
        }
        self.ratio
    }

    pub fn locked(&self) -> bool {
        self.locked
    }

    pub fn unstable(&self) -> bool {
        self.unstable
    }

    pub fn last_error(&self) -> f64 {
        self.last_error
    }

    pub fn max_ppm(&self) -> f64 {
        self.max_correction * 1e6
    }
}

/// Async input path: fixed engine-rate output frames, variable device-rate
/// input frames read from the ring (Rubato `SincFixedOut`).
pub struct InputResampler {
    resampler: SincFixedOut<f32>,
    channels: usize,
    chunk_size: usize,
    max_input: usize,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
    interleaved_tmp: Vec<f32>,
}

impl InputResampler {
    pub fn new(
        quality: crate::config::ResamplerQuality,
        channels: usize,
        chunk_size: usize,
        max_relative_ratio: f64,
    ) -> Result<Self, String> {
        let params = sinc_parameters(quality);
        let resampler = SincFixedOut::<f32>::new(1.0, max_relative_ratio, params, chunk_size, channels)
            .map_err(|e| format!("failed to create input resampler: {e}"))?;
        let max_input = resampler.input_frames_max() + 4;
        Ok(Self {
            resampler,
            channels,
            chunk_size,
            max_input,
            planar_in: vec![vec![0.0; max_input]; channels],
            planar_out: vec![vec![0.0; chunk_size]; channels],
            interleaved_tmp: vec![0.0; channels * max_input],
        })
    }

    /// Produce exactly `chunk_size` output frames from the ring.
    /// `dst` is interleaved device audio and must hold at least
    /// `chunk_size * channels` samples.
    /// Returns the number of input frames that were missing (underflow).
    pub fn process(&mut self, ratio: f64, ring: &RingConsumer, dst: &mut [f32]) -> usize {
        let _ = self.resampler.set_resample_ratio(ratio, true);
        let needed = self.resampler.input_frames_next().min(self.max_input);
        let ch = self.channels;
        // Zero the temporary input so missing frames are silence.
        self.interleaved_tmp[..needed * ch].fill(0.0);
        let popped = ring.pop(&mut self.interleaved_tmp[..needed * ch], needed);
        let missing = needed.saturating_sub(popped);
        for c in 0..ch {
            let pin = &mut self.planar_in[c];
            for f in 0..needed {
                pin[f] = self.interleaved_tmp[f * ch + c];
            }
        }
        // SincFixedOut ignores extra input beyond input_frames_next().
        if let Ok((_in_used, out_frames)) =
            self.resampler
                .process_into_buffer(&self.planar_in, &mut self.planar_out, None)
        {
            let copy_frames = out_frames.min(self.chunk_size).min(dst.len() / ch);
            for c in 0..ch {
                let pout = &self.planar_out[c];
                for f in 0..copy_frames {
                    dst[f * ch + c] = pout[f];
                }
            }
        } else {
            let n = self.chunk_size.min(dst.len() / ch) * ch;
            dst[..n].fill(0.0);
        }
        missing
    }

    pub fn chunk_size(&self) -> usize {
        self.chunk_size
    }
}

/// Async output path: fixed engine-rate input frames, variable device-rate
/// output frames written to the ring (Rubato `SincFixedIn`).
pub struct OutputResampler {
    resampler: SincFixedIn<f32>,
    channels: usize,
    chunk_size: usize,
    max_output: usize,
    planar_in: Vec<Vec<f32>>,
    planar_out: Vec<Vec<f32>>,
    interleaved_tmp: Vec<f32>,
}

impl OutputResampler {
    pub fn new(
        quality: crate::config::ResamplerQuality,
        channels: usize,
        chunk_size: usize,
        max_relative_ratio: f64,
    ) -> Result<Self, String> {
        let params = sinc_parameters(quality);
        let resampler = SincFixedIn::<f32>::new(1.0, max_relative_ratio, params, chunk_size, channels)
            .map_err(|e| format!("failed to create output resampler: {e}"))?;
        let max_output = resampler.output_frames_max() + 8;
        Ok(Self {
            resampler,
            channels,
            chunk_size,
            max_output,
            planar_in: vec![vec![0.0; chunk_size]; channels],
            planar_out: vec![vec![0.0; max_output]; channels],
            interleaved_tmp: vec![0.0; channels * max_output],
        })
    }

    /// Resample `chunk_size` interleaved device-source frames into
    /// `interleaved_tmp[..returned_frames * channels]`.
    pub fn process(&mut self, ratio: f64, planar_src: &[Vec<f32>]) -> &[f32] {
        let _ = self.resampler.set_resample_ratio(ratio, true);
        for c in 0..self.channels {
            self.planar_in[c][..self.chunk_size].copy_from_slice(&planar_src[c][..self.chunk_size]);
        }
        match self
            .resampler
            .process_into_buffer(&self.planar_in, &mut self.planar_out, None)
        {
            Ok((_in_used, out_frames)) => {
                let n = out_frames.min(self.max_output);
                let ch = self.channels;
                for c in 0..ch {
                    let pout = &self.planar_out[c];
                    for f in 0..n {
                        self.interleaved_tmp[f * ch + c] = pout[f];
                    }
                }
                &self.interleaved_tmp[..n * ch]
            }
            Err(_) => &self.interleaved_tmp[..0],
        }
    }

    pub fn chunk_size(&self) -> usize {
        self.chunk_size
    }

    pub fn channels(&self) -> usize {
        self.channels
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rt::ring::ring;

    #[test]
    fn drift_controller_converges_and_clamps() {
        let mut c = DriftController::new(256.0, 1000, 256.0 / 48_000.0);
        // The producer is 100 ppm faster than the consumer. Keep a fractional
        // reservoir but expose integer frame fill to the controller, exactly
        // like the real ring buffer.
        let mut fill_exact = 256.0f64;
        for _ in 0..(48_000 / 256 * 4) {
            // SincFixedOut produces 256 output frames and consumes 256/ratio
            // input frames from the ring.
            let consumed = 256.0 / c.ratio();
            fill_exact = (fill_exact + 256.0 * 1.0001 - consumed).clamp(0.0, 512.0);
            // The controller samples fill after the pop.
            c.update(fill_exact as usize, 256.0 / 48_000.0);
        }
        assert!(c.ratio() < 1.0 && c.ratio() > 0.998, "ratio={}", c.ratio());
        assert!(c.locked(), "controller should lock: ratio={} err={}", c.ratio(), c.last_error());
        assert!((fill_exact - 256.0).abs() < 40.0, "fill near target: {fill_exact}");
        assert!((c.ratio() - 1.0).abs() * 1e6 <= 1100.0);
    }

    #[test]
    fn drift_controller_reports_unstable_when_clamped() {
        let mut c = DriftController::new(256.0, 100, 256.0 / 48_000.0);
        for _ in 0..2000 {
            c.update(512, 256.0 / 48_000.0);
        }
        assert!(c.unstable());
        assert!(!c.locked());
        assert!((c.max_ppm() - 100.0).abs() < 1e-6);
    }

    #[test]
    fn input_resampler_produces_finite_bounded_output() {
        let (mut prod, cons, _probe) = ring(4096, 2);
        let block = 256usize;
        let mut r = InputResampler::new(crate::config::ResamplerQuality::Balanced, 2, block, 1.002).unwrap();
        let rate = 48_000.0f64;
        let mut phase = 0.0f64;
        // Prefill 2 blocks so the sinc history is primed.
        for _ in 0..64 {
            let mut input = vec![0.0f32; block * 2];
            for f in 0..block {
                let s = (phase * std::f64::consts::TAU).sin() as f32 * 0.5;
                input[f * 2] = s;
                input[f * 2 + 1] = -s;
                phase += 440.0 / rate;
            }
            prod.push(&input, block);
        }
        let mut out = vec![0.0f32; block * 2];
        let mut count = 0usize;
        for _ in 0..10 {
            let missing = r.process(1.0, &cons, &mut out);
            assert_eq!(missing, 0);
            for (i, &s) in out.iter().enumerate() {
                assert!(s.is_finite(), "sample {i} is not finite");
                assert!(s.abs() <= 1.2, "sample {i} out of range: {s}");
            }
            count += block;
        }
        assert_eq!(count, 2560);
        // With matching rates, output should be a clean 440 Hz sine: verify
        // that every 100-frame window carries signal energy.
        for window in out.chunks_exact(2 * 100) {
            let energy: f32 = window.iter().map(|v| v * v).sum();
            assert!(energy > 0.001, "resampler produced silence");
        }
    }
}
