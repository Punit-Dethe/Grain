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

/// Center X coordinate of bar `index` inside the `WAVE_WIDTH` slot (exact 1:1
/// match to `waveBarX` in `src/app/overlay/wave.ts`).
pub fn bar_center_x(index: usize) -> f32 {
    let pitch = WAVE_BAR_WIDTH + WAVE_BAR_GAP;
    let used = BAR_COUNT as f32 * pitch - WAVE_BAR_GAP;
    (WAVE_WIDTH - used) * 0.5 + index as f32 * pitch + WAVE_BAR_WIDTH * 0.5
}

/// Render the 13-bar waveform into a premultiplied RGBA8 pixel buffer using an
/// exact analytical signed-distance-field (SDF) for rounded vertical capsules.
///
/// Gives mathematically uniform `1.7px` subpixel gaps, true semicircular round
/// caps, and smooth anti-aliasing at any DPI — eliminating integer pixel
/// snapping artifacts on 100% DPI displays.
pub fn render_waveform_rgba(
    bars: &[f64; BAR_COUNT],
    scale: u32,
    color_rgb: (u8, u8, u8),
    opacity: f32,
    out: &mut [u8],
) {
    let s = scale.max(1) as f32;
    let w = (WAVE_WIDTH as u32) * scale.max(1);
    let h = (WAVE_HEIGHT as u32) * scale.max(1);
    debug_assert_eq!(out.len(), (w * h * 4) as usize);
    out.fill(0);

    let radius = (WAVE_BAR_WIDTH * 0.5) * s;
    let cy = (WAVE_HEIGHT * 0.5) * s;
    // Softness of 0.75 physical pixels gives crisp, Chromium-like AA edges.
    let aa = 0.75_f32;
    let max_half = ((WAVE_MAX_HEIGHT - WAVE_BAR_WIDTH) * 0.5) * s;
    let (cr, cg, cb) = (color_rgb.0 as f32, color_rgb.1 as f32, color_rgb.2 as f32);
    let op = opacity.clamp(0.0, 1.0);

    for (i, &val) in bars.iter().enumerate() {
        let cx = bar_center_x(i) * s;
        let half_seg = (val.clamp(0.0, 1.0) as f32) * max_half;

        let x0 = ((cx - radius - aa - 1.0).floor().max(0.0) as u32).min(w);
        let x1 = ((cx + radius + aa + 1.0).ceil().max(0.0) as u32).min(w);
        let y0 = ((cy - half_seg - radius - aa - 1.0).floor().max(0.0) as u32).min(h);
        let y1 = ((cy + half_seg + radius + aa + 1.0).ceil().max(0.0) as u32).min(h);

        for py in y0..y1 {
            let dy = ((py as f32 + 0.5 - cy).abs() - half_seg).max(0.0);
            let row = (py * w) as usize;
            for px in x0..x1 {
                let dx = (px as f32 + 0.5 - cx).abs();
                let dist = (dx * dx + dy * dy).sqrt() - radius;
                let cov = ((0.5 - dist / aa).clamp(0.0, 1.0)) * op;
                if cov <= 0.0 {
                    continue;
                }
                let off = (row + px as usize) * 4;
                // Bars do not overlap horizontally, so max-blend is exact.
                let new_a = (cov * 255.0).round().min(255.0) as u8;
                if new_a > out[off + 3] {
                    let premul = new_a as f32 / 255.0;
                    out[off] = (cr * premul).round() as u8;
                    out[off + 1] = (cg * premul).round() as u8;
                    out[off + 2] = (cb * premul).round() as u8;
                    out[off + 3] = new_a;
                }
            }
        }
    }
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

/// Analytical premultiplied RGBA8 renderer for the Agent listening notch's
/// living, voice-reactive multi-color gradient aura (light sky blue blended
/// smoothly with warm sunset orange and golden yellow).
///
/// Renders into `out` (`width * height * 4` bytes, premultiplied RGBA8).
pub fn render_agent_voice_aura(
    width: u32,
    height: u32,
    voice_level: f32,
    phase: f32,
    active: f32,
    out: &mut [u8],
) {
    let w = width as usize;
    let h = height as usize;
    let needed = w * h * 4;
    if out.len() < needed || w == 0 || h == 0 {
        return;
    }
    let act = active.clamp(0.0, 1.0);
    if act <= 0.002 {
        out[..needed].fill(0);
        return;
    }

    // 5-stop cyclic luminous palette: sky blue -> light ice blue -> sunlit gold ->
    // warm sunset orange -> soft periwinkle -> back to sky blue (zero muddy grey band).
    const STOPS: [(f32, [f32; 3]); 6] = [
        (0.00, [56.0, 189.0, 248.0]),  // #38bdf8 sky blue
        (0.24, [125.0, 211.0, 252.0]), // #7dd3fc light blue
        (0.46, [253.0, 224.0, 71.0]),  // #fde047 warm yellow
        (0.68, [251.0, 146.0, 60.0]),  // #fb923c sunset orange
        (0.86, [129.0, 140.0, 248.0]), // #818cf8 luminous periwinkle bridge
        (1.00, [56.0, 189.0, 248.0]),  // #38bdf8 wrap
    ];

    let sample_palette = |t: f32| -> [f32; 3] {
        let p = t.rem_euclid(1.0);
        for seg in STOPS.windows(2) {
            let (t0, c0) = seg[0];
            let (t1, c1) = seg[1];
            if p >= t0 && p <= t1 {
                let f = ((p - t0) / (t1 - t0)).clamp(0.0, 1.0);
                // Smoothstep interpolation keeps transitions silky.
                let s = f * f * (3.0 - 2.0 * f);
                return [
                    c0[0] + (c1[0] - c0[0]) * s,
                    c0[1] + (c1[1] - c0[1]) * s,
                    c0[2] + (c1[2] - c0[2]) * s,
                ];
            }
        }
        STOPS[0].1
    };

    let lvl = voice_level.clamp(0.0, 1.0);
    let tau = std::f32::consts::TAU;
    let w_inv = 1.0 / (w.max(1) as f32);
    let h_inv = 1.0 / (h.max(1) as f32);

    // Precompute per-column color + organic wave crest so the inner loop is tiny.
    let mut col_rgb = vec![[0.0_f32; 3]; w];
    let mut col_boost = vec![0.0_f32; w];
    let mut col_crest = vec![0.0_f32; w];
    for x in 0..w {
        let u = (x as f32 + 0.5) * w_inv;
        // Two counter-drifting waves mix light blue and warm orange/yellow organically.
        let warp = 0.09 * (u * tau + phase * 1.15).sin()
            + 0.05 * (u * tau * 2.0 - phase * 1.75).cos();
        let c1 = sample_palette(u * 0.95 - phase * 0.14 + warp);
        let c2 = sample_palette(u * 0.70 + phase * 0.11 + 0.38 - warp * 0.6);
        let mix_w = 0.35 + 0.30 * (u * tau * 0.8 + phase * 0.85).sin();
        col_rgb[x] = [
            c1[0] * (1.0 - mix_w) + c2[0] * mix_w,
            c1[1] * (1.0 - mix_w) + c2[1] * mix_w,
            c1[2] * (1.0 - mix_w) + c2[2] * mix_w,
        ];
        // Subtle travelling brightness shimmer across the width.
        let shimmer = 0.86 + 0.14 * (u * tau * 1.5 - phase * 2.1).sin();
        // Gentle horizontal vignette at extreme left/right corners.
        let edge = (u / 0.05).min(1.0).min(((1.0 - u) / 0.05).min(1.0));
        col_boost[x] = shimmer * (0.72 + 0.28 * edge);
        // Voice-reactive vertical crest ripples smoothly along the notch.
        col_crest[x] = (0.06 + 0.11 * lvl) * (u * tau * 1.6 - phase * 2.4).sin()
            + (0.04 + 0.07 * lvl) * (u * tau * 2.7 + phase * 1.9).cos();
    }

    // How high the glow climbs from the bottom edge (v=1 is bottom, v=0 is top).
    // At silence: hugs the lower ~58% softly; at loud voice: surges up to ~100%.
    let reach = 0.56 + 0.44 * lvl;
    let base_alpha = (0.34 + 0.52 * lvl) * act;

    for y in 0..h {
        // v = 0 at top edge, 1 at bottom edge.
        let v = (y as f32 + 0.5) * h_inv;
        let row = y * w;
        for x in 0..w {
            let local_reach = (reach + col_crest[x]).clamp(0.28, 1.15);
            let dist_from_bottom = 1.0 - v;
            let norm = (1.0 - dist_from_bottom / local_reach).clamp(0.0, 1.0);
            // Smooth curve: rich glow at bottom tapering gently upward so white text stays crisp.
            let vertical = norm.powf(1.55);
            // Extra crisp luminous bottom-edge rim when voice is active.
            let rim = if v > 0.82 {
                let r = ((v - 0.82) / 0.18).clamp(0.0, 1.0);
                r * r * (0.18 + 0.32 * lvl) * act
            } else {
                0.0
            };
            let alpha = (vertical * base_alpha * col_boost[x] + rim).clamp(0.0, 0.94);
            let off = (row + x) * 4;
            if alpha <= 0.002 {
                out[off] = 0;
                out[off + 1] = 0;
                out[off + 2] = 0;
                out[off + 3] = 0;
            } else {
                let rgb = col_rgb[x];
                // Subtle white-hot lift right on the bottom rim during loud speech.
                let lift = rim * 45.0;
                let r = (rgb[0] + lift).min(255.0);
                let g = (rgb[1] + lift).min(255.0);
                let b = (rgb[2] + lift).min(255.0);
                let a_u8 = (alpha * 255.0).round().min(255.0) as u8;
                let pm = a_u8 as f32 / 255.0;
                out[off] = (r * pm).round() as u8;
                out[off + 1] = (g * pm).round() as u8;
                out[off + 2] = (b * pm).round() as u8;
                out[off + 3] = a_u8;
            }
        }
    }
}

/// Analytical premultiplied RGBA8 renderer for the 120x6 retracted Agent sliver's
/// sweeping progress line (warm orange/yellow when working; cool blue when speaking).
pub fn render_agent_sliver_bar(width: u32, height: u32, phase: f32, speaking: bool, out: &mut [u8]) {
    let w = width as usize;
    let h = height as usize;
    let needed = w * h * 4;
    if out.len() < needed || w == 0 || h == 0 {
        return;
    }
    const WORK: [[f32; 3]; 3] = [
        [255.0, 122.0, 24.0],
        [255.0, 179.0, 71.0],
        [255.0, 214.0, 102.0],
    ];
    const SPEAK: [[f32; 3]; 3] = [
        [47.0, 123.0, 255.0],
        [79.0, 168.0, 255.0],
        [127.0, 211.0, 255.0],
    ];
    let stops = if speaking { &SPEAK } else { &WORK };
    let r = (h as f32) * 0.5;
    let wf = w as f32;
    let hf = h as f32;

    for y in 0..h {
        let py = y as f32 + 0.5;
        let row = y * w;
        for x in 0..w {
            let px = x as f32 + 0.5;
            // Pill-cap SDF coverage for smooth rounded ends.
            let cx = px.clamp(r, wf - r);
            let cy = hf * 0.5;
            let dist = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt() - r;
            let cov = (0.5 - dist).clamp(0.0, 1.0);
            let off = (row + x) * 4;
            if cov <= 0.002 {
                out[off] = 0;
                out[off + 1] = 0;
                out[off + 2] = 0;
                out[off + 3] = 0;
                continue;
            }
            let t = (px / wf - phase).rem_euclid(1.0) * 3.0;
            let i0 = (t.floor() as usize) % 3;
            let i1 = (i0 + 1) % 3;
            let f = t.fract();
            let cr = stops[i0][0] + (stops[i1][0] - stops[i0][0]) * f;
            let cg = stops[i0][1] + (stops[i1][1] - stops[i0][1]) * f;
            let cb = stops[i0][2] + (stops[i1][2] - stops[i0][2]) * f;
            let a_u8 = (cov * 255.0).round().min(255.0) as u8;
            let pm = a_u8 as f32 / 255.0;
            out[off] = (cr * pm).round() as u8;
            out[off + 1] = (cg * pm).round() as u8;
            out[off + 2] = (cb * pm).round() as u8;
            out[off + 3] = a_u8;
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
