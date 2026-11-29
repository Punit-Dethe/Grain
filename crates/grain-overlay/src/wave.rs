//! Grain's traveling-wave damped-spring waveform physics.
//!
//! 1:1 port of `src/app/overlay/wave.ts` so the Slint overlay reproduces the
//! exact organic spring feel, attack/release envelope, and center-outward wave
//! propagation of the dictation pill.

use std::f64::consts::PI;

pub const MAX_BARS: usize = 48;
const HISTORY: usize = 24;
const HZ: f64 = 60.0;

pub const WAVE_WIDTH: f32 = 51.0;
pub const WAVE_HEIGHT: f32 = 26.0;
pub const WAVE_BAR_WIDTH: f32 = 2.0;
pub const WAVE_BAR_GAP: f32 = 1.7;
/// Native compact renderer: 40px body, 0.85 shrink, 1.12 boost, 0.62 fill.
pub const WAVE_MAX_HEIGHT: f32 = 40.0 * 0.85 * 1.12 * 0.62;
/// 13 bars fit cleanly in the 51px waveform slot.
pub const BAR_COUNT: usize = 13;

/// Compute RMS amplitude from Handy's normalized FFT buckets (`0.0..=1.0`).
pub fn audio_amplitude(levels: &[f32]) -> f32 {
    let mut sum = 0.0_f64;
    let mut count = 0usize;
    for &level in levels {
        if !level.is_finite() {
            continue;
        }
        let v = (level as f64).clamp(0.0, 1.0);
        sum += v * v;
        count += 1;
    }
    if count > 0 {
        (sum / count as f64).sqrt() as f32
    } else {
        0.0
    }
}

/// Visible total height of a bar with 2px round caps (`WAVE_BAR_WIDTH` at rest,
/// growing smoothly up to `WAVE_MAX_HEIGHT`).
pub fn bar_pixel_height(value: f64) -> f32 {
    let clamped = value.clamp(0.0, 1.0) as f32;
    WAVE_BAR_WIDTH + clamped * (WAVE_MAX_HEIGHT - WAVE_BAR_WIDTH)
}

#[derive(Debug, Clone)]
pub struct WaveField {
    pub bars: [f64; BAR_COUNT],
    velocity: [f64; BAR_COUNT],
    history: [f64; HISTORY],
    level: f64,
    written: usize,
    accumulated: f64,
}

impl Default for WaveField {
    fn default() -> Self {
        Self::new()
    }
}

impl WaveField {
    pub fn new() -> Self {
        Self {
            bars: [0.0; BAR_COUNT],
            velocity: [0.0; BAR_COUNT],
            history: [0.0; HISTORY],
            level: 0.0,
            written: 0,
            accumulated: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.bars.fill(0.0);
        self.velocity.fill(0.0);
        self.history.fill(0.0);
        self.level = 0.0;
        self.written = 0;
        self.accumulated = 0.0;
    }

    fn at(&self, back: usize) -> f64 {
        let newest = self.written.saturating_sub(1);
        let oldest = newest.saturating_sub(HISTORY - 1);
        let index = newest.saturating_sub(back).max(oldest).min(newest);
        self.history[index % HISTORY]
    }

    pub fn advance(&mut self, seconds: f64, amplitude: f32) {
        let dt = seconds.clamp(0.0, 0.1);
        let target = (amplitude as f64).clamp(0.0, 1.0);
        let tau = if target > self.level { 0.028 } else { 0.14 };
        self.level += (target - self.level) * (1.0 - (-dt / tau).exp());
        self.accumulated += dt * HZ;
        let mut budget = HISTORY;
        while self.accumulated >= 1.0 && budget > 0 {
            budget -= 1;
            self.accumulated -= 1.0;
            self.history[self.written % HISTORY] = self.level;
            self.written += 1;
        }
        if self.accumulated >= 1.0 {
            self.accumulated = 0.0;
        }

        let n = BAR_COUNT;
        let edge = ((n - 1) / 2).min(3);
        let f = 1.0 + 2.0 * dt * 26.0;
        let hoo = dt * 26.0 * 26.0;
        let hhoo = dt * hoo;
        let inverse = 1.0 / (f + hhoo);

        for i in 0..n {
            let position = if n <= 1 {
                0.5
            } else {
                i as f64 / (n - 1) as f64
            };
            let back = (position - 0.5).abs() * 2.0 * 0.22 * HZ + self.accumulated;
            let whole = back.floor() as usize;
            let frac = back - whole as f64;
            let delayed = if self.written == 0 {
                self.level
            } else {
                let a = self.at(whole);
                let b = self.at(whole + 1);
                a + (b - a) * frac
            };
            let distance = i.min(n - 1 - i);
            let gain = if edge > 0 && distance < edge {
                0.3 + 0.7 * (0.5 - 0.5 * (PI * (distance + 1) as f64 / (edge + 1) as f64).cos())
            } else {
                1.0
            };

            let x = self.bars[i];
            let v = self.velocity[i];
            let target_bar = delayed * gain;
            self.bars[i] = ((f * x + dt * v + hhoo * target_bar) * inverse).clamp(0.0, 1.0);
            self.velocity[i] = (v + hoo * (target_bar - x)) * inverse;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rms_amplitude_matches_ts_semantics() {
        assert_eq!(audio_amplitude(&[]), 0.0);
        assert_eq!(audio_amplitude(&[f32::NAN, f32::INFINITY]), 0.0);
        assert!((audio_amplitude(&[0.5, 0.5, 0.5]) - 0.5).abs() < 1e-6);
        assert!((audio_amplitude(&[2.0, -1.0]) - (0.5_f32).sqrt()).abs() < 1e-6);
    }

    #[test]
    fn wave_field_responds_and_decays_smoothly() {
        let mut field = WaveField::new();
        for _ in 0..20 {
            field.advance(1.0 / 60.0, 0.8);
        }
        // Center bar should lead edge bars due to traveling wave + cosine taper.
        let center = field.bars[BAR_COUNT / 2];
        let edge = field.bars[0];
        assert!(center > 0.2, "center bar should rise: {center}");
        assert!(center > edge, "center ({center}) should exceed edge ({edge})");

        for _ in 0..120 {
            field.advance(1.0 / 60.0, 0.0);
        }
        assert!(field.bars[BAR_COUNT / 2] < 0.05, "bars should settle near zero");
    }
}
