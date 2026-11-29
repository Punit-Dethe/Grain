//! Resident native Slint overlay worker for Grain's dictation overlays.
//!
//! Reads newline-delimited JSON [`HostMessage`] commands on `stdin` and writes
//! [`OverlayAction`] events on `stdout`. When `stdin` closes (parent exit or
//! crash), the worker exits cleanly so no orphan process is left behind.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod platform_win;

use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, BufRead, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use grain_overlay::protocol::{
    AgentNotchPhase, HostMessage, OfferKind, OverlayAction, OverlayEdge, OverlayStatePayload,
    OverlayStrings, WindowPlacement,
};
use grain_overlay::wave::{
    render_agent_sliver_bar, render_waveform_rgba, WaveField, WAVE_HEIGHT, WAVE_WIDTH,
};
use slint::{
    ComponentHandle, Image, LogicalPosition, LogicalSize, Model, ModelRc, PhysicalPosition,
    PhysicalSize, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
    WindowPosition, WindowSize,
};

slint::include_modules!();

/// Duration to wait for the exit fade before unmapping the native OS window.
const HIDE_ANIM_MS: u64 = 240;
/// Safety fallback hide delay when closing the Agent notch (host normally sends
/// an immediate hide right after the native resting sliver is revealed so the
/// handoff has zero blank gap).
const AGENT_HIDE_ANIM_MS: u64 = 380;
/// Hover duration before opening the full Agent chat WebView (matches grain_notch_sliver.rs).
const AGENT_HOVER_OPEN_MS: u64 = 500;
/// 2x supersampled analytical SDF rasterization scale for the 51x26 waveform.
const WAVE_RENDER_SCALE: u32 = 2;
const WAVE_IMG_W: u32 = (WAVE_WIDTH as u32) * WAVE_RENDER_SCALE;
const WAVE_IMG_H: u32 = (WAVE_HEIGHT as u32) * WAVE_RENDER_SCALE;
/// Resolution for the retracted 120x6 Agent sliver's sweeping bar (3.2 KB).
const AGENT_SLIVER_W: u32 = 204;
const AGENT_SLIVER_H: u32 = 4;

/// Unified phrase-set smooth fade-in parameters for live preview text.
/// Rapid incremental ASR updates are briefly coalesced into a natural phrase
/// set so the whole set fades in together smoothly instead of popping word by word.
const WORD_FADE_MS: f32 = 340.0;
const PHRASE_COALESCE_MS: u64 = 120;
const PHRASE_FLUSH_WORDS: usize = 3;
const MAX_LIVE_LINES: usize = 8;
const MAX_TRACKED_WORDS: usize = 128;
const MAX_WIDTH_CACHE: usize = 256;

fn word_fade_opacity(born_at: Instant, now: Instant) -> f32 {
    if now <= born_at {
        return 0.0;
    }
    let t = (now.duration_since(born_at).as_secs_f32() * 1000.0 / WORD_FADE_MS).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

struct PlacedWord {
    text: String,
    born_at: Instant,
    x: f32,
    y: f32,
    opacity: f32,
}

/// Tracks live preview words across streaming updates, coalescing rapid partial
/// ticks into natural phrase sets that fade in together smoothly while keeping
/// already-displayed words rock-solid.
struct LiveTextTracker {
    all_words: Vec<(String, Instant)>,
    window_offset: usize,
    placed: Vec<PlacedWord>,
    model: Rc<VecModel<LiveWord>>,
    width_cache: HashMap<String, f32>,
    space_w: f32,
    line_h: f32,
    last_text: String,
    last_max_w: f32,
    last_rtl: bool,
    pending_text: Option<String>,
    pending_since: Option<Instant>,
    content_h: f32,
    any_fading: bool,
}

impl LiveTextTracker {
    fn new() -> Self {
        Self {
            all_words: Vec::new(),
            window_offset: 0,
            placed: Vec::new(),
            model: Rc::new(VecModel::default()),
            width_cache: HashMap::new(),
            space_w: 0.0,
            line_h: 0.0,
            last_text: String::new(),
            last_max_w: 0.0,
            last_rtl: false,
            pending_text: None,
            pending_since: None,
            content_h: 0.0,
            any_fading: false,
        }
    }

    fn model_rc(&self) -> ModelRc<LiveWord> {
        ModelRc::from(self.model.clone())
    }

    fn reset(&mut self, ui: &OverlayWindow, clear_cache: bool) {
        self.all_words.clear();
        self.window_offset = 0;
        self.placed.clear();
        self.model.set_vec(Vec::new());
        self.last_text.clear();
        self.pending_text = None;
        self.pending_since = None;
        self.content_h = 0.0;
        self.any_fading = false;
        if clear_cache {
            self.all_words.shrink_to_fit();
            self.placed.shrink_to_fit();
            self.last_text.shrink_to_fit();
            self.width_cache.clear();
            self.width_cache.shrink_to_fit();
            self.space_w = 0.0;
            self.line_h = 0.0;
        }
        ui.set_live_content_h(0.0);
    }

    fn ensure_metrics(&mut self, ui: &OverlayWindow) {
        if self.space_w > 0.0 && self.line_h > 0.0 {
            return;
        }
        ui.set_probe_text(SharedString::from("ab"));
        let ab = ui.get_probe_width();
        let lh = ui.get_probe_line_height();
        ui.set_probe_text(SharedString::from("a b"));
        let a_b = ui.get_probe_width();
        ui.set_probe_text(SharedString::default());
        self.space_w = (a_b - ab).clamp(3.0, 8.0);
        // Match overlay.css: 15px * 1.35 = 20.25px line-height.
        self.line_h = lh.max(20.25);
    }

    fn word_width(&mut self, ui: &OverlayWindow, word: &str) -> f32 {
        if let Some(&w) = self.width_cache.get(word) {
            return w;
        }
        if self.width_cache.len() >= MAX_WIDTH_CACHE {
            self.width_cache.clear();
        }
        ui.set_probe_text(SharedString::from(word));
        let w = ui.get_probe_width().max(1.0);
        ui.set_probe_text(SharedString::default());
        self.width_cache.insert(word.to_string(), w);
        w
    }

    /// Submit updated streaming text. First words of a session, empty clears,
    /// `flush_now` (e.g. transcribing/working), or bursts of >= PHRASE_FLUSH_WORDS
    /// commit immediately; smaller mid-phrase increments coalesce briefly so a
    /// complete phrase set fades in together smoothly.
    fn submit_text(
        &mut self,
        ui: &OverlayWindow,
        text: &str,
        rtl: bool,
        flush_now: bool,
        now: Instant,
    ) {
        let max_w = ui.get_live_max_line_width().max(40.0);
        if text == self.last_text
            && self.pending_text.is_none()
            && (max_w - self.last_max_w).abs() < 0.5
            && rtl == self.last_rtl
        {
            return;
        }

        let new_word_count = text.split_whitespace().count();
        let prev_word_count = self.window_offset + self.all_words.len();
        let is_initial = prev_word_count == 0;
        let added_words = new_word_count.saturating_sub(prev_word_count);
        let width_or_dir_changed =
            (max_w - self.last_max_w).abs() >= 0.5 || rtl != self.last_rtl;

        if flush_now
            || is_initial
            || new_word_count == 0
            || added_words >= PHRASE_FLUSH_WORDS
            || width_or_dir_changed
        {
            self.pending_text = None;
            self.pending_since = None;
            self.commit_text(ui, text, rtl, now);
            return;
        }

        self.pending_text = Some(text.to_string());
        if self.pending_since.is_none() {
            self.pending_since = Some(now);
        }
    }

    fn commit_text(&mut self, ui: &OverlayWindow, text: &str, rtl: bool, now: Instant) {
        let max_w = ui.get_live_max_line_width().max(40.0);
        self.last_text.clear();
        self.last_text.push_str(text);
        self.last_max_w = max_w;
        self.last_rtl = rtl;

        let tokens: Vec<&str> = text.split_whitespace().collect();
        if tokens.is_empty() {
            self.all_words.clear();
            self.window_offset = 0;
            self.placed.clear();
            self.model.set_vec(Vec::new());
            self.content_h = 0.0;
            self.any_fading = false;
            ui.set_live_content_h(0.0);
            return;
        }

        self.ensure_metrics(ui);

        // Keep only a bounded trailing window of MAX_TRACKED_WORDS so multi-hour
        // dictations stay strictly O(1) in both RAM and per-update layout CPU.
        let new_offset = tokens.len().saturating_sub(MAX_TRACKED_WORDS);
        if new_offset > self.window_offset {
            let drop_n = (new_offset - self.window_offset).min(self.all_words.len());
            self.all_words.drain(..drop_n);
            self.window_offset = new_offset;
        } else if new_offset < self.window_offset {
            self.all_words.clear();
            self.window_offset = new_offset;
        }
        let window_tokens = &tokens[self.window_offset..];

        // Preserve existing `born_at` timestamps for the matching word prefix so
        // settled words never flicker. All newly arrived words in this phrase set
        // share the same `born_at = now` so they fade in smoothly together as one set.
        let common = self
            .all_words
            .iter()
            .zip(window_tokens.iter())
            .take_while(|((old, _), new)| old.as_str() == **new)
            .count();
        self.all_words.truncate(common);
        for tok in &window_tokens[common..] {
            self.all_words.push(((*tok).to_string(), now));
        }

        // Measure and greedily wrap words into lines (read `&str` directly without cloning).
        let widths: Vec<f32> = window_tokens
            .iter()
            .map(|tok| self.word_width(ui, tok))
            .collect();

        // Each line holds (word_indices, total_line_width).
        let mut lines: Vec<(Vec<usize>, f32)> = Vec::new();
        let mut cur_line: Vec<usize> = Vec::new();
        let mut cur_w: f32 = 0.0;
        for (idx, &w) in widths.iter().enumerate() {
            let needed = if cur_line.is_empty() {
                w
            } else {
                cur_w + self.space_w + w
            };
            if !cur_line.is_empty() && needed > max_w {
                lines.push((std::mem::take(&mut cur_line), cur_w));
                cur_line.push(idx);
                cur_w = w;
            } else {
                cur_line.push(idx);
                cur_w = needed;
            }
        }
        if !cur_line.is_empty() {
            lines.push((cur_line, cur_w));
        }

        // Keep only the latest MAX_LIVE_LINES lines so long dictations stay O(1).
        let start_line = lines.len().saturating_sub(MAX_LIVE_LINES);
        let kept_lines = &lines[start_line..];

        self.placed.clear();
        let mut slint_words = Vec::with_capacity(self.all_words.len().min(64));
        for (row, (indices, line_w)) in kept_lines.iter().enumerate() {
            let y = (row as f32) * self.line_h;
            if rtl {
                let mut cursor = max_w;
                for &idx in indices {
                    let w = widths[idx];
                    cursor -= w;
                    let x = cursor.max(0.0);
                    let (ref word_str, born_at) = self.all_words[idx];
                    let opacity = word_fade_opacity(born_at, now);
                    self.placed.push(PlacedWord {
                        text: word_str.clone(),
                        born_at,
                        x,
                        y,
                        opacity,
                    });
                    slint_words.push(LiveWord {
                        text: SharedString::from(word_str.as_str()),
                        x,
                        y,
                        opacity,
                    });
                    cursor -= self.space_w;
                }
            } else {
                let _ = line_w;
                let mut cursor = 0.0_f32;
                for &idx in indices {
                    let w = widths[idx];
                    let x = cursor;
                    let (ref word_str, born_at) = self.all_words[idx];
                    let opacity = word_fade_opacity(born_at, now);
                    self.placed.push(PlacedWord {
                        text: word_str.clone(),
                        born_at,
                        x,
                        y,
                        opacity,
                    });
                    slint_words.push(LiveWord {
                        text: SharedString::from(word_str.as_str()),
                        x,
                        y,
                        opacity,
                    });
                    cursor += w + self.space_w;
                }
            }
        }

        self.model.set_vec(slint_words);
        self.content_h = (kept_lines.len() as f32) * self.line_h;
        self.any_fading = self.placed.iter().any(|w| w.opacity < 1.0);
        ui.set_live_content_h(self.content_h);
    }

    fn tick(&mut self, ui: &OverlayWindow, rtl: bool, now: Instant) {
        if let Some(since) = self.pending_since {
            if now.duration_since(since) >= Duration::from_millis(PHRASE_COALESCE_MS) {
                if let Some(pending) = self.pending_text.take() {
                    self.pending_since = None;
                    self.commit_text(ui, &pending, rtl, now);
                }
            }
        }

        if !self.any_fading {
            return;
        }
        let mut still_fading = false;
        for (i, w) in self.placed.iter_mut().enumerate() {
            if w.opacity >= 1.0 {
                continue;
            }
            let next = word_fade_opacity(w.born_at, now);
            if next < 1.0 {
                still_fading = true;
            }
            if (next - w.opacity).abs() > 0.002 || next >= 1.0 {
                w.opacity = next;
                if i < self.model.row_count() {
                    self.model.set_row_data(
                        i,
                        LiveWord {
                            text: SharedString::from(w.text.as_str()),
                            x: w.x,
                            y: w.y,
                            opacity: w.opacity,
                        },
                    );
                }
            }
        }
        self.any_fading = still_fading;
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveOffer {
    Clipboard(u32),
    Dictionary(u32),
}

struct RuntimeState {
    edge: OverlayEdge,
    hide_compact_close: bool,
    agent_notch_autohide: bool,
    strings: OverlayStrings,
    presentation: OverlayStatePayload,
    model_loading: bool,
    model_load_started: Option<Instant>,
    slow_model_load: bool,
    amplitude: f32,
    wave: WaveField,
    /// The waveform image on screen already shows the settled (silent) bars,
    /// so the 60Hz loop can skip rasterizing identical frames.
    wave_rest_drawn: bool,
    live_text: LiveTextTracker,
    last_session_id: u64,
    last_frame: Instant,
    spinner_phase: f32,
    pulse_phase: f32,
    elapsed_secs: u64,
    active_offer: Option<ActiveOffer>,
    offer_busy: bool,
    offer_failed: bool,
    countdown_started: Option<Instant>,
    countdown_total_ms: u64,
    window_visible: bool,
    hiding: bool,
    show_generation: u64,
    last_placement: Option<WindowPlacement>,
    // --- Agent listening / working / speaking notch state --------------------
    agent_active: bool,
    agent_generation: u64,
    agent_phase: AgentNotchPhase,
    agent_sliver_phase: f32,
    agent_hovering: bool,
    agent_hover_fired: bool,
    agent_expand_timer: Timer,
    agent_hover_timer: Timer,
    anim_timer: Timer,
    second_timer: Timer,
    hide_timer: Timer,
    slow_load_timer: Timer,
}

impl RuntimeState {
    fn new() -> Self {
        Self {
            edge: OverlayEdge::Bottom,
            hide_compact_close: false,
            agent_notch_autohide: false,
            strings: OverlayStrings::default(),
            presentation: OverlayStatePayload::default(),
            model_loading: false,
            model_load_started: None,
            slow_model_load: false,
            amplitude: 0.0,
            wave: WaveField::new(),
            wave_rest_drawn: false,
            live_text: LiveTextTracker::new(),
            last_session_id: 0,
            last_frame: Instant::now(),
            spinner_phase: 0.0,
            pulse_phase: 0.0,
            elapsed_secs: 0,
            active_offer: None,
            offer_busy: false,
            offer_failed: false,
            countdown_started: None,
            countdown_total_ms: 0,
            window_visible: false,
            hiding: false,
            show_generation: 0,
            last_placement: None,
            agent_active: false,
            agent_generation: 0,
            agent_phase: AgentNotchPhase::Starting,
            agent_sliver_phase: 0.0,
            agent_hovering: false,
            agent_hover_fired: false,
            agent_expand_timer: Timer::default(),
            agent_hover_timer: Timer::default(),
            anim_timer: Timer::default(),
            second_timer: Timer::default(),
            hide_timer: Timer::default(),
            slow_load_timer: Timer::default(),
        }
    }

    fn reset_wave(&mut self) {
        self.wave.reset();
        self.wave_rest_drawn = false;
        self.amplitude = 0.0;
    }

    fn build_wave_image(&self) -> Image {
        let (color, opacity) = if self.presentation.ready {
            ((0xe4, 0xe4, 0xdf), 1.0_f32)
        } else {
            ((0xa3, 0xa0, 0x9a), 0.35_f32)
        };
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(WAVE_IMG_W, WAVE_IMG_H);
        render_waveform_rgba(
            &self.wave.bars,
            WAVE_RENDER_SCALE,
            color,
            opacity,
            buf.make_mut_bytes(),
        );
        Image::from_rgba8_premultiplied(buf)
    }

    fn build_agent_sliver_image(&self) -> Image {
        let speaking = self.agent_phase == AgentNotchPhase::Speaking;
        let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(AGENT_SLIVER_W, AGENT_SLIVER_H);
        render_agent_sliver_bar(
            AGENT_SLIVER_W,
            AGENT_SLIVER_H,
            self.agent_sliver_phase,
            speaking,
            buf.make_mut_bytes(),
        );
        Image::from_rgba8_premultiplied(buf)
    }

    /// Drop any hover-to-open in progress: the fill retracts, the timer stops.
    fn clear_agent_hover(&mut self, ui: &OverlayWindow) {
        self.agent_hover_timer.stop();
        self.agent_hovering = false;
        self.agent_hover_fired = false;
        ui.set_agent_hovering(false);
    }

    fn needs_anim_timer(&self) -> bool {
        if !self.window_visible || self.hiding {
            return false;
        }
        if self.agent_active {
            return matches!(
                self.agent_phase,
                AgentNotchPhase::Working | AgentNotchPhase::Speaking
            );
        }
        if self.presentation.dictionary.is_some() || self.presentation.clipboard_offer.is_some() {
            return self.countdown_started.is_some() && self.countdown_total_ms > 0;
        }
        matches!(
            self.presentation.state.as_str(),
            "recording" | "streaming" | "transcribing" | "processing"
        )
    }

    fn needs_second_timer(&self) -> bool {
        !self.agent_active
            && self.window_visible
            && !self.hiding
            && self.presentation.visible
            && self.presentation.state == "streaming"
            && !self.presentation.working
            && self.presentation.dictionary.is_none()
            && self.presentation.clipboard_offer.is_none()
    }
}

fn send_action(action: &OverlayAction) {
    if let Ok(line) = serde_json::to_string(action) {
        let mut out = io::stdout().lock();
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    }
}

/// Minimal standard base64 decoder so the overlay worker needs no extra crate.
fn decode_base64(input: &str) -> Option<Vec<u8>> {
    fn val(b: u8) -> Option<u8> {
        match b {
            b'A'..=b'Z' => Some(b - b'A'),
            b'a'..=b'z' => Some(b - b'a' + 26),
            b'0'..=b'9' => Some(b - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    let mut buf: u32 = 0;
    let mut bits: u8 = 0;
    for &b in bytes {
        if b == b'=' || b.is_ascii_whitespace() {
            continue;
        }
        buf = (buf << 6) | val(b)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

fn decode_icon_image(b64: &str, width: u32, height: u32) -> Option<Image> {
    if width == 0 || height == 0 {
        return None;
    }
    let bytes = decode_base64(b64)?;
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    if bytes.len() != expected {
        return None;
    }
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(width, height);
    buffer.make_mut_bytes().copy_from_slice(&bytes);
    Some(Image::from_rgba8_premultiplied(buffer))
}

fn apply_placement(ui: &OverlayWindow, placement: WindowPlacement) {
    #[cfg(windows)]
    platform_win::set_window_scale((placement.dpi_scale * placement.text_scale).max(0.5));

    let win = ui.window();
    if placement.physical {
        win.set_size(WindowSize::Physical(PhysicalSize::new(
            placement.width.max(1),
            placement.height.max(1),
        )));
        win.set_position(WindowPosition::Physical(PhysicalPosition::new(
            placement.x,
            placement.y,
        )));
    } else {
        win.set_size(WindowSize::Logical(LogicalSize::new(
            placement.width.max(1) as f32,
            placement.height.max(1) as f32,
        )));
        win.set_position(WindowPosition::Logical(LogicalPosition::new(
            placement.x as f32,
            placement.y as f32,
        )));
    }
}

fn sync_ui(ui: &OverlayWindow, st: &mut RuntimeState) {
    ui.set_anchor_top(st.edge == OverlayEdge::Top);
    ui.set_rtl(st.strings.rtl);
    ui.set_show_close(!st.hide_compact_close);

    // Update app icon only when host signals an icon change (saves redundant pixel uploads).
    if st.presentation.icon_update {
        if let Some(ref b64) = st.presentation.icon_rgba_b64 {
            if let Some(img) =
                decode_icon_image(b64, st.presentation.icon_width, st.presentation.icon_height)
            {
                ui.set_app_icon(img);
                ui.set_has_app_icon(true);
            } else {
                ui.set_has_app_icon(false);
            }
        } else {
            ui.set_has_app_icon(false);
        }
        st.presentation.icon_update = false;
    }

    let p = &st.presentation;

    if !p.visible && p.notice.is_none() && p.clipboard_offer.is_none() && p.dictionary.is_none() {
        ui.set_shown(false);
        return;
    }

    // Priority matches RecordingOverlay.tsx:
    // 1. Dictionary offer (unless clipboard offer is active)
    // 2. Clipboard offer or status notice
    // 3. Streaming dictation panel
    // 4. Compact dictation / transcribing / processing pill
    if let Some(dict) = p.dictionary.as_ref().filter(|_| p.visible && p.clipboard_offer.is_none()) {
        let next_offer = Some(ActiveOffer::Dictionary(dict.id));
        if st.active_offer != next_offer {
            st.active_offer = next_offer;
            st.offer_busy = false;
            st.offer_failed = dict.remaining_ms.is_none();
            st.countdown_total_ms = dict.remaining_ms.unwrap_or(0);
            st.countdown_started = dict.remaining_ms.map(|_| Instant::now());
        } else if dict.remaining_ms.is_none() {
            st.offer_failed = true;
            st.offer_busy = false;
            st.countdown_started = None;
        }
        ui.set_mode(SharedString::from("dictionary"));
        ui.set_offer_title(SharedString::from(if st.offer_failed {
            &st.strings.dictionary_error
        } else {
            &st.strings.dictionary_title
        }));
        ui.set_offer_accept(SharedString::from(&st.strings.dictionary_accept));
        ui.set_offer_decline(SharedString::from(&st.strings.dictionary_dismiss));
        ui.set_dict_original(SharedString::from(&dict.original));
        ui.set_dict_corrected(SharedString::from(&dict.corrected));
        ui.set_offer_busy(st.offer_busy);
        ui.set_offer_has_countdown(dict.remaining_ms.is_some());
        if let Some(started) = st.countdown_started.filter(|_| st.countdown_total_ms > 0) {
            let elapsed = started.elapsed().as_millis() as f32;
            let prog = (1.0 - elapsed / st.countdown_total_ms as f32).clamp(0.0, 1.0);
            ui.set_countdown_progress(prog);
        } else {
            ui.set_countdown_progress(0.0);
        }
        ui.set_shown(!st.hiding);
        return;
    }

    if let Some(ref clip) = p.clipboard_offer {
        let next_offer = Some(ActiveOffer::Clipboard(clip.id));
        if st.active_offer != next_offer {
            st.active_offer = next_offer;
            st.offer_busy = false;
            st.offer_failed = false;
            st.countdown_total_ms = clip.remaining_ms;
            st.countdown_started = Some(Instant::now());
        }
        ui.set_mode(SharedString::from("clipboard"));
        ui.set_offer_title(SharedString::from(if st.offer_failed {
            &st.strings.clipboard_error
        } else {
            &st.strings.clipboard_title
        }));
        ui.set_offer_accept(SharedString::from(&st.strings.clipboard_accept));
        ui.set_offer_decline(SharedString::from(&st.strings.clipboard_decline));
        ui.set_offer_busy(st.offer_busy);
        ui.set_offer_has_countdown(true);
        if let Some(started) = st.countdown_started.filter(|_| st.countdown_total_ms > 0) {
            let elapsed = started.elapsed().as_millis() as f32;
            let prog = (1.0 - elapsed / st.countdown_total_ms as f32).clamp(0.0, 1.0);
            ui.set_countdown_progress(prog);
        }
        ui.set_shown(!st.hiding);
        return;
    }

    st.active_offer = None;
    st.offer_busy = false;
    st.offer_failed = false;
    st.countdown_started = None;

    if let Some(ref notice) = p.notice {
        ui.set_mode(SharedString::from("notice"));
        ui.set_notice_text(SharedString::from(notice));
        ui.set_shown(!st.hiding);
        return;
    }

    let is_streaming = p.state == "streaming";
    let has_text = !p.committed.is_empty() || !p.tentative.is_empty();
    let live_open = is_streaming && (has_text || st.slow_model_load);
    let busy = if is_streaming {
        p.working
    } else {
        matches!(p.state.as_str(), "transcribing" | "processing")
    };

    let work_label = if is_streaming {
        if p.work_kind == "polishing" {
            &st.strings.processing
        } else if st.model_loading {
            &st.strings.loading_model
        } else {
            &st.strings.transcribing
        }
    } else if p.state == "processing" {
        &st.strings.processing
    } else if st.model_loading {
        &st.strings.loading_model
    } else {
        &st.strings.transcribing
    };

    let live_text = if has_text {
        match (p.committed.is_empty(), p.tentative.is_empty()) {
            (false, false) => format!("{} {}", p.committed, p.tentative),
            (false, true) => p.committed.clone(),
            (true, false) => p.tentative.clone(),
            (true, true) => String::new(),
        }
    } else if st.slow_model_load && is_streaming {
        st.strings.loading_model.clone()
    } else {
        String::new()
    };

    ui.set_mode(SharedString::from(if is_streaming {
        "streaming"
    } else {
        "compact"
    }));
    ui.set_ready(p.ready);
    ui.set_working(busy);
    ui.set_prompt_recording(p.prompt_recording);
    ui.set_show_app_icon(p.app_icon_enabled);
    ui.set_work_label(SharedString::from(work_label));
    ui.set_live_open(live_open);
    let rtl = st.strings.rtl;
    if live_open {
        st.live_text
            .submit_text(ui, &live_text, rtl, busy, Instant::now());
    } else {
        st.live_text.reset(ui, false);
    }
    ui.set_timer_text(SharedString::from(format!(
        "{}:{:02}",
        st.elapsed_secs / 60,
        st.elapsed_secs % 60
    )));
    if !busy {
        let img = st.build_wave_image();
        ui.set_wave_image(img);
        st.wave_rest_drawn = st.wave.is_at_rest();
    }
    ui.set_shown(!st.hiding);
}

fn update_timers(ui_weak: &slint::Weak<OverlayWindow>, state_rc: &Rc<RefCell<RuntimeState>>) {
    let mut st = state_rc.borrow_mut();

    // 1. 60Hz animation timer (waveform / spinner / ready pulse / word fades / offer countdown)
    if st.needs_anim_timer() {
        if !st.anim_timer.running() {
            st.last_frame = Instant::now();
            let ui_w = ui_weak.clone();
            let st_rc = state_rc.clone();
            st.anim_timer
                .start(TimerMode::Repeated, Duration::from_millis(16), move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    let now = Instant::now();
                    let dt = now.duration_since(st.last_frame).as_secs_f64().clamp(0.0, 0.1);
                    st.last_frame = now;

                    // Agent notch: the retracted sliver's sweep (the hover fill
                    // is a Slint animation; only its 500ms open timer is ours).
                    if st.agent_active {
                        if matches!(
                            st.agent_phase,
                            AgentNotchPhase::Working | AgentNotchPhase::Speaking
                        ) {
                            // Exact 1.4s sweep matching WORK_PERIOD in grain_notch_sliver.rs.
                            st.agent_sliver_phase =
                                (st.agent_sliver_phase + dt as f32 / 1.4) % 1.0;
                            let bar = st.build_agent_sliver_image();
                            ui.set_agent_sliver_image(bar);
                        }
                        return;
                    }

                    // Countdown bar progress
                    if let Some(started) = st.countdown_started {
                        if st.countdown_total_ms > 0 {
                            let elapsed = started.elapsed().as_millis() as f32;
                            let prog =
                                (1.0 - elapsed / st.countdown_total_ms as f32).clamp(0.0, 1.0);
                            ui.set_countdown_progress(prog);
                        }
                        return;
                    }

                    // Flush coalesced phrase sets and advance smooth unified fade-in.
                    let rtl = st.strings.rtl;
                    st.live_text.tick(&ui, rtl, now);

                    let is_streaming = st.presentation.state == "streaming";
                    let busy = if is_streaming {
                        st.presentation.working
                    } else {
                        matches!(st.presentation.state.as_str(), "transcribing" | "processing")
                    };

                    if busy {
                        st.spinner_phase = (st.spinner_phase + dt as f32 / 0.7) % 1.0;
                        ui.set_spinner_phase(st.spinner_phase);
                    } else {
                        let amp = if st.presentation.ready {
                            st.amplitude
                        } else {
                            0.0
                        };
                        st.wave.advance(dt, amp);
                        let at_rest = st.wave.is_at_rest();
                        if !(at_rest && st.wave_rest_drawn) {
                            let img = st.build_wave_image();
                            ui.set_wave_image(img);
                            st.wave_rest_drawn = at_rest;
                        }
                        if st.presentation.ready {
                            st.pulse_phase = (st.pulse_phase + dt as f32 / 1.9) % 1.0;
                            ui.set_pulse_phase(st.pulse_phase);
                        }
                    }
                });
        }
    } else if st.anim_timer.running() {
        st.anim_timer.stop();
    }

    // 2. 1s elapsed timer during live streaming
    if st.needs_second_timer() {
        if !st.second_timer.running() {
            let ui_w = ui_weak.clone();
            let st_rc = state_rc.clone();
            st.second_timer
                .start(TimerMode::Repeated, Duration::from_secs(1), move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    if st.presentation.ready {
                        st.elapsed_secs += 1;
                        ui.set_timer_text(SharedString::from(format!(
                            "{}:{:02}",
                            st.elapsed_secs / 60,
                            st.elapsed_secs % 60
                        )));
                    }
                });
        }
    } else if st.second_timer.running() {
        st.second_timer.stop();
    }
}

fn schedule_slow_load_check(
    ui_weak: &slint::Weak<OverlayWindow>,
    state_rc: &Rc<RefCell<RuntimeState>>,
) {
    let mut st = state_rc.borrow_mut();
    st.slow_load_timer.stop();
    st.slow_model_load = false;
    if !st.model_loading || !st.presentation.visible || st.presentation.state != "streaming" {
        return;
    }
    let elapsed = st
        .model_load_started
        .map(|s| s.elapsed())
        .unwrap_or(Duration::ZERO);
    let wait = Duration::from_secs(2).saturating_sub(elapsed);
    let ui_w = ui_weak.clone();
    let st_rc = state_rc.clone();
    st.slow_load_timer
        .start(TimerMode::SingleShot, wait, move || {
            let Some(ui) = ui_w.upgrade() else {
                return;
            };
            let mut st = st_rc.borrow_mut();
            if st.model_loading && st.presentation.visible && st.presentation.state == "streaming" {
                st.slow_model_load = true;
                sync_ui(&ui, &mut st);
            }
        });
}

fn handle_host_message(
    ui: &OverlayWindow,
    ui_weak: &slint::Weak<OverlayWindow>,
    state_rc: &Rc<RefCell<RuntimeState>>,
    msg: HostMessage,
) {
    match msg {
        HostMessage::Configure {
            edge,
            hide_compact_close,
            agent_notch_autohide,
            strings,
        } => {
            let mut st = state_rc.borrow_mut();
            st.edge = edge;
            st.hide_compact_close = hide_compact_close;
            st.agent_notch_autohide = agent_notch_autohide;
            st.strings = strings;
            ui.set_agent_autohide(agent_notch_autohide);
            if st.window_visible {
                if st.agent_active {
                    ui.set_rtl(st.strings.rtl);
                    ui.set_agent_label(SharedString::from(st.strings.agent_listening.as_str()));
                } else {
                    sync_ui(ui, &mut st);
                }
            }
        }
        HostMessage::Show { placement, state } => {
            {
                let mut st = state_rc.borrow_mut();
                st.show_generation = st.show_generation.wrapping_add(1);
                st.hide_timer.stop();
                st.agent_expand_timer.stop();
                st.agent_active = false;
                st.clear_agent_hover(ui);
                st.hiding = false;

                let is_new_capture = state.session_id != 0
                    && state.session_id != st.last_session_id
                    && matches!(state.state.as_str(), "recording" | "streaming");
                if is_new_capture || !st.window_visible {
                    st.last_session_id = state.session_id;
                    st.reset_wave();
                    st.live_text.reset(ui, false);
                    st.elapsed_secs = 0;
                }
                st.presentation = state;
                if let Some(p) = placement {
                    st.last_placement = Some(p);
                    apply_placement(ui, p);
                }
                sync_ui(ui, &mut st);
                if !st.window_visible {
                    let _ = ui.show();
                    st.window_visible = true;
                }
            }
            schedule_slow_load_check(ui_weak, state_rc);
            update_timers(ui_weak, state_rc);
        }
        HostMessage::Update { state, placement } => {
            let became_streaming;
            {
                let mut st = state_rc.borrow_mut();
                let was_streaming = st.presentation.state == "streaming";
                if state.session_id != 0
                    && state.session_id != st.last_session_id
                    && matches!(state.state.as_str(), "recording" | "streaming")
                {
                    if st.last_session_id != 0 {
                        st.reset_wave();
                        st.live_text.reset(ui, false);
                        st.elapsed_secs = 0;
                    }
                    st.last_session_id = state.session_id;
                }
                st.presentation = state;
                became_streaming = !was_streaming && st.presentation.state == "streaming";
                if let Some(p) = placement {
                    st.last_placement = Some(p);
                    apply_placement(ui, p);
                }
                if st.window_visible && !st.agent_active {
                    sync_ui(ui, &mut st);
                }
            }
            if became_streaming {
                schedule_slow_load_check(ui_weak, state_rc);
            }
            update_timers(ui_weak, state_rc);
        }
        HostMessage::SetPlacement { placement } => {
            let mut st = state_rc.borrow_mut();
            st.last_placement = Some(placement);
            apply_placement(ui, placement);
        }
        HostMessage::MicLevel { amplitude } => {
            state_rc.borrow_mut().amplitude = amplitude.clamp(0.0, 1.0);
        }
        HostMessage::SetModelLoading { loading } => {
            {
                let mut st = state_rc.borrow_mut();
                st.model_loading = loading;
                if loading {
                    if st.model_load_started.is_none() {
                        st.model_load_started = Some(Instant::now());
                    }
                } else {
                    st.model_load_started = None;
                    st.slow_model_load = false;
                }
                if st.window_visible && !st.agent_active {
                    sync_ui(ui, &mut st);
                }
            }
            schedule_slow_load_check(ui_weak, state_rc);
        }
        HostMessage::OfferFailed { kind, id } => {
            let mut st = state_rc.borrow_mut();
            if st.agent_active {
                return;
            }
            let matches_current = matches!(
                (kind, st.active_offer),
                (OfferKind::Dictionary, Some(ActiveOffer::Dictionary(cur))) if cur == id
            ) || matches!(
                (kind, st.active_offer),
                (OfferKind::Clipboard, Some(ActiveOffer::Clipboard(cur))) if cur == id
            );
            if matches_current {
                st.offer_busy = false;
                st.offer_failed = true;
                sync_ui(ui, &mut st);
            }
        }
        HostMessage::AgentNotch {
            phase,
            generation,
            placement,
        } => {
            let need_expand_kick;
            let show_gen;
            {
                let mut st = state_rc.borrow_mut();
                // Fast-path: Starting -> Listening on the same active summon has the
                // exact same visual ("Listening…"), so avoid touching placement or
                // images mid-expansion animation (prevents frame jitter).
                if st.agent_active
                    && !st.hiding
                    && st.agent_generation == generation
                    && placement.is_none()
                    && st.agent_phase == AgentNotchPhase::Starting
                    && phase == AgentNotchPhase::Listening
                {
                    st.agent_phase = phase;
                    ui.set_agent_phase(SharedString::from("listening"));
                    return;
                }

                st.show_generation = st.show_generation.wrapping_add(1);
                show_gen = st.show_generation;
                st.hide_timer.stop();
                st.slow_load_timer.stop();
                st.second_timer.stop();
                st.hiding = false;
                st.active_offer = None;
                st.offer_busy = false;
                st.offer_failed = false;
                st.countdown_started = None;
                st.countdown_total_ms = 0;

                let is_new_agent = !st.agent_active || st.agent_generation != generation;
                if is_new_agent {
                    st.live_text.reset(ui, false);
                    st.clear_agent_hover(ui);
                    st.amplitude = 0.0;
                }
                st.agent_active = true;
                st.agent_generation = generation;
                st.agent_phase = phase;

                if let Some(p) = placement {
                    st.last_placement = Some(p);
                    apply_placement(ui, p);
                }

                let phase_str = match phase {
                    AgentNotchPhase::Starting => "starting",
                    AgentNotchPhase::Listening => "listening",
                    AgentNotchPhase::Working => "working",
                    AgentNotchPhase::Speaking => "speaking",
                };
                // Always show "Listening…" across both Starting and Listening so
                // the label never jumps mid-entrance.
                let label = st.strings.agent_listening.clone();
                ui.set_rtl(st.strings.rtl);
                ui.set_agent_autohide(st.agent_notch_autohide);
                ui.set_agent_phase(SharedString::from(phase_str));
                ui.set_agent_label(SharedString::from(label));
                if matches!(phase, AgentNotchPhase::Working | AgentNotchPhase::Speaking) {
                    let bar = st.build_agent_sliver_image();
                    ui.set_agent_sliver_image(bar);
                }
                ui.set_mode(SharedString::from("agent_notch"));

                let wants_expanded = matches!(
                    phase,
                    AgentNotchPhase::Starting | AgentNotchPhase::Listening
                );
                if is_new_agent && wants_expanded {
                    // Paint frame 0 retracted (0x0 if autohide, 120x6 sliver otherwise)
                    // then expand smoothly on the very next frame.
                    ui.set_agent_expanded(false);
                    need_expand_kick = true;
                } else {
                    st.agent_expand_timer.stop();
                    ui.set_agent_expanded(wants_expanded);
                    need_expand_kick = false;
                }

                if !st.window_visible {
                    let _ = ui.show();
                    st.window_visible = true;
                }
            }
            if need_expand_kick {
                let ui_w = ui_weak.clone();
                let st_rc = state_rc.clone();
                state_rc.borrow_mut().agent_expand_timer.start(
                    TimerMode::SingleShot,
                    Duration::from_millis(16),
                    move || {
                        let Some(ui) = ui_w.upgrade() else {
                            return;
                        };
                        let st = st_rc.borrow();
                        if st.show_generation == show_gen
                            && st.agent_active
                            && !st.hiding
                            && matches!(
                                st.agent_phase,
                                AgentNotchPhase::Starting | AgentNotchPhase::Listening
                            )
                        {
                            ui.set_agent_expanded(true);
                        }
                    },
                );
            }
            update_timers(ui_weak, state_rc);
        }
        HostMessage::AgentNotchHide { immediate } => {
            let generation;
            {
                let mut st = state_rc.borrow_mut();
                if !st.agent_active {
                    return;
                }
                st.agent_expand_timer.stop();
                st.clear_agent_hover(ui);
                st.anim_timer.stop();
                if immediate {
                    st.hide_timer.stop();
                    st.agent_active = false;
                    st.hiding = false;
                    let _ = ui.hide();
                    st.window_visible = false;
                    ui.set_mode(SharedString::from("hidden"));
                    return;
                }
                st.hiding = true;
                ui.set_agent_phase(SharedString::from("closing"));
                ui.set_agent_expanded(false);
                generation = st.show_generation;
            }
            let ui_w = ui_weak.clone();
            let st_rc = state_rc.clone();
            state_rc.borrow_mut().hide_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(AGENT_HIDE_ANIM_MS),
                move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    if st.show_generation != generation {
                        return;
                    }
                    let _ = ui.hide();
                    st.window_visible = false;
                    st.hiding = false;
                    st.agent_active = false;
                    st.amplitude = 0.0;
                    ui.set_mode(SharedString::from("hidden"));
                },
            );
        }
        HostMessage::Hide => {
            let generation;
            {
                let mut st = state_rc.borrow_mut();
                if st.agent_active {
                    return;
                }
                st.hiding = true;
                st.presentation.visible = false;
                st.presentation.ready = false;
                st.presentation.prompt_recording = false;
                st.anim_timer.stop();
                st.second_timer.stop();
                st.slow_load_timer.stop();
                ui.set_shown(false);
                generation = st.show_generation;
            }
            let ui_w = ui_weak.clone();
            let st_rc = state_rc.clone();
            state_rc.borrow_mut().hide_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(HIDE_ANIM_MS),
                move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    if st.show_generation != generation {
                        return;
                    }
                    let _ = ui.hide();
                    st.window_visible = false;
                    st.hiding = false;
                    st.reset_wave();
                    st.live_text.reset(&ui, true);
                    st.presentation.committed = String::new();
                    st.presentation.tentative = String::new();
                    st.presentation.notice = None;
                    st.presentation.dictionary = None;
                    st.presentation.clipboard_offer = None;
                    ui.set_mode(SharedString::from("hidden"));
                },
            );
        }
        HostMessage::Shutdown => {
            let _ = slint::quit_event_loop();
        }
    }
}

#[cfg(windows)]
fn configure_platform() -> Result<(), Box<dyn std::error::Error>> {
    platform_win::WinLayeredPlatform::install()?;
    Ok(())
}

#[cfg(not(windows))]
fn configure_platform() -> Result<(), Box<dyn std::error::Error>> {
    use i_slint_backend_winit::winit::window::WindowLevel;

    let mut builder = i_slint_backend_winit::Backend::builder();
    if let Ok(renderer) = std::env::var("GRAIN_OVERLAY_RENDERER") {
        if !renderer.is_empty() {
            builder = builder.with_renderer_name(renderer);
        }
    }

    #[cfg(target_os = "macos")]
    {
        use i_slint_backend_winit::winit::platform::macos::{
            ActivationPolicy, EventLoopBuilderExtMacOS,
        };
        builder = builder.with_event_loop_builder(|el| {
            el.with_activation_policy(ActivationPolicy::Accessory);
        });
    }

    builder = builder.with_window_attributes_hook(|attrs| {
        attrs
            .with_transparent(true)
            .with_decorations(false)
            .with_resizable(false)
            .with_visible(false)
            .with_active(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
    });

    let backend = builder.build()?;
    slint::platform::set_platform(Box::new(backend))?;
    Ok(())
}

/// Optional standalone demo mode (`grain-overlay --demo`) for local visual and RAM testing.
fn run_demo_thread(ui_weak: slint::Weak<OverlayWindow>, state_rc: Rc<RefCell<RuntimeState>>) {
    // Drive demo stages directly with Slint timers on the UI thread (zero cross-thread state).
    let stage = Rc::new(RefCell::new(0usize));
    let timer = Box::leak(Box::new(Timer::default()));
    let ui_w = ui_weak.clone();
    let st_rc = state_rc.clone();

    let run_stage = move |idx: usize| {
        let Some(ui) = ui_w.upgrade() else { return };
        let placement_compact = WindowPlacement {
            physical: false,
            x: 520,
            y: 680,
            width: 266,
            height: 50,
            dpi_scale: 1.0,
            text_scale: 1.0,
        };
        let placement_live = WindowPlacement {
            physical: false,
            x: 450,
            y: 610,
            width: 400,
            height: 120,
            dpi_scale: 1.0,
            text_scale: 1.0,
        };
        let placement_offer = WindowPlacement {
            physical: false,
            x: 450,
            y: 554,
            width: 400,
            height: 176,
            dpi_scale: 1.0,
            text_scale: 1.0,
        };

        match idx % 6 {
            0 => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Show {
                        placement: Some(placement_compact),
                        state: OverlayStatePayload {
                            visible: true,
                            state: "recording".into(),
                            ready: true,
                            session_id: 1,
                            app_icon_enabled: true,
                            ..Default::default()
                        },
                    },
                );
                handle_host_message(&ui, &ui_w, &st_rc, HostMessage::MicLevel { amplitude: 0.65 });
            }
            1 => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Show {
                        placement: Some(placement_live),
                        state: OverlayStatePayload {
                            visible: true,
                            state: "streaming".into(),
                            ready: true,
                            session_id: 2,
                            app_icon_enabled: true,
                            committed: "Testing Grain's new native Slint overlay".into(),
                            tentative: "with smooth expansion animation".into(),
                            ..Default::default()
                        },
                    },
                );
                handle_host_message(&ui, &ui_w, &st_rc, HostMessage::MicLevel { amplitude: 0.8 });
            }
            2 => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Update {
                        placement: None,
                        state: OverlayStatePayload {
                            visible: true,
                            state: "streaming".into(),
                            ready: false,
                            session_id: 2,
                            app_icon_enabled: true,
                            working: true,
                            work_kind: "polishing".into(),
                            committed: "Testing Grain's new native Slint overlay with smooth expansion animation".into(),
                            ..Default::default()
                        },
                    },
                );
            }
            3 => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Show {
                        placement: Some(placement_offer),
                        state: OverlayStatePayload {
                            visible: true,
                            state: "dictionary".into(),
                            dictionary: Some(grain_overlay::protocol::DictionaryOfferPayload {
                                id: 1,
                                original: "Puneet".into(),
                                corrected: "Punit".into(),
                                remaining_ms: Some(10_000),
                            }),
                            ..Default::default()
                        },
                    },
                );
            }
            4 => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Show {
                        placement: Some(placement_offer),
                        state: OverlayStatePayload {
                            visible: true,
                            state: "copy".into(),
                            clipboard_offer: Some(grain_overlay::protocol::ClipboardOfferPayload {
                                id: 2,
                                remaining_ms: 10_000,
                            }),
                            ..Default::default()
                        },
                    },
                );
            }
            _ => {
                handle_host_message(
                    &ui,
                    &ui_w,
                    &st_rc,
                    HostMessage::Show {
                        placement: Some(placement_compact),
                        state: OverlayStatePayload {
                            visible: true,
                            state: "notice".into(),
                            notice: Some("Copied to clipboard".into()),
                            ..Default::default()
                        },
                    },
                );
            }
        }
    };

    run_stage(0);
    timer.start(TimerMode::Repeated, Duration::from_secs(3), move || {
        let mut s = stage.borrow_mut();
        *s += 1;
        run_stage(*s);
    });
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let demo_mode = std::env::args().any(|a| a == "--demo");

    configure_platform()?;

    let ui = OverlayWindow::new()?;
    let state_rc = Rc::new(RefCell::new(RuntimeState::new()));
    {
        let st = state_rc.borrow();
        let initial_wave = st.build_wave_image();
        ui.set_wave_image(initial_wave);
        ui.set_live_words(st.live_text.model_rc());
    }

    // Wire user interaction callbacks back to host over stdout.
    ui.on_cancel_clicked(|| send_action(&OverlayAction::Cancel));
    {
        let ui_w = ui.as_weak();
        let st_rc = state_rc.clone();
        ui.on_offer_accept_clicked(move || {
            let mut st = st_rc.borrow_mut();
            if st.offer_busy {
                return;
            }
            let Some(offer) = st.active_offer else {
                return;
            };
            st.offer_busy = true;
            if let Some(ui) = ui_w.upgrade() {
                ui.set_offer_busy(true);
            }
            match offer {
                ActiveOffer::Dictionary(id) => {
                    send_action(&OverlayAction::ResolveDictionary { id, save: true });
                }
                ActiveOffer::Clipboard(id) => {
                    send_action(&OverlayAction::ResolveClipboard { id, copy: true });
                }
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let st_rc = state_rc.clone();
        ui.on_offer_decline_clicked(move || {
            let mut st = st_rc.borrow_mut();
            if st.offer_busy {
                return;
            }
            let Some(offer) = st.active_offer else {
                return;
            };
            st.offer_busy = true;
            if let Some(ui) = ui_w.upgrade() {
                ui.set_offer_busy(true);
            }
            match offer {
                ActiveOffer::Dictionary(id) => {
                    send_action(&OverlayAction::ResolveDictionary { id, save: false });
                }
                ActiveOffer::Clipboard(id) => {
                    send_action(&OverlayAction::ResolveClipboard { id, copy: false });
                }
            }
        });
    }
    {
        let st_rc = state_rc.clone();
        ui.on_agent_cancel_clicked(move || {
            let st = st_rc.borrow();
            if st.agent_active {
                send_action(&OverlayAction::AgentCancel {
                    generation: st.agent_generation,
                });
            }
        });
    }
    {
        let st_rc = state_rc.clone();
        ui.on_agent_open_clicked(move || {
            let mut st = st_rc.borrow_mut();
            if st.agent_active && !st.hiding {
                st.agent_hover_fired = true;
                send_action(&OverlayAction::AgentOpen {
                    generation: st.agent_generation,
                });
            }
        });
    }
    {
        let ui_w = ui.as_weak();
        let st_rc = state_rc.clone();
        ui.on_agent_hover_changed(move |hovered| {
            let Some(ui) = ui_w.upgrade() else {
                return;
            };
            let mut st = st_rc.borrow_mut();
            if !st.agent_active || st.hiding {
                return;
            }
            if !hovered {
                st.clear_agent_hover(&ui);
                return;
            }
            if st.agent_hovering {
                return;
            }
            st.agent_hovering = true;
            st.agent_hover_fired = false;
            ui.set_agent_hovering(true);
            // Warm the chat WebView while the fill grows, so opening is instant.
            send_action(&OverlayAction::AgentPrewarm {
                generation: st.agent_generation,
            });
            // The fill is a Slint animation; this one-shot opens the chat when it is full.
            let st_rc = st_rc.clone();
            st.agent_hover_timer.start(
                TimerMode::SingleShot,
                Duration::from_millis(AGENT_HOVER_OPEN_MS),
                move || {
                    let mut st = st_rc.borrow_mut();
                    if st.agent_active && st.agent_hovering && !st.hiding && !st.agent_hover_fired {
                        st.agent_hover_fired = true;
                        send_action(&OverlayAction::AgentOpen {
                            generation: st.agent_generation,
                        });
                    }
                },
            );
        });
    }

    if demo_mode {
        run_demo_thread(ui.as_weak(), state_rc.clone());
    } else {
        // Channel + stdin reader thread: forwards parsed HostMessage into Slint's event loop.
        let (tx, rx) = std::sync::mpsc::channel::<HostMessage>();
        let rx_rc = Rc::new(RefCell::new(rx));

        let ui_w = ui.as_weak();
        let st_rc = state_rc.clone();
        let drain = move || {
            let Some(ui) = ui_w.upgrade() else {
                return;
            };
            while let Ok(msg) = rx_rc.borrow().try_recv() {
                handle_host_message(&ui, &ui_w, &st_rc, msg);
            }
        };

        // Keep the drain closure accessible via an invoke_from_event_loop wakeup.
        // We store it in a thread-local on the UI thread so the stdin thread can trigger it.
        thread_local! {
            static DRAIN_FN: RefCell<Option<Box<dyn Fn()>>> = RefCell::new(None);
        }
        DRAIN_FN.with(|slot| *slot.borrow_mut() = Some(Box::new(drain)));

        std::thread::spawn(move || {
            let stdin = io::stdin();
            let mut line = String::new();
            let mut locked = stdin.lock();
            loop {
                line.clear();
                match locked.read_line(&mut line) {
                    // Parent closed stdin, or the pipe broke / sent bad UTF-8:
                    // exit either way, so no orphan worker outlives a dead channel.
                    Ok(0) | Err(_) => {
                        let _ = tx.send(HostMessage::Shutdown);
                        let _ = slint::invoke_from_event_loop(|| {
                            DRAIN_FN.with(|slot| {
                                if let Some(f) = slot.borrow().as_ref() {
                                    f();
                                }
                            });
                        });
                        break;
                    }
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        if let Ok(msg) = serde_json::from_str::<HostMessage>(trimmed) {
                            if tx.send(msg).is_err() {
                                break;
                            }
                            let _ = slint::invoke_from_event_loop(|| {
                                DRAIN_FN.with(|slot| {
                                    if let Some(f) = slot.borrow().as_ref() {
                                        f();
                                    }
                                });
                            });
                        }
                    }
                }
            }
        });

        send_action(&OverlayAction::Ready);
    }

    slint::run_event_loop_until_quit()?;
    Ok(())
}

#[cfg(all(test, windows))]
mod visual_tests {
    use super::*;
    use slint::platform::software_renderer::{
        MinimalSoftwareWindow, PremultipliedRgbaColor, RepaintBufferType, TargetPixel,
    };
    use slint::platform::{Platform, PlatformError, WindowAdapter, WindowEvent};

    #[repr(transparent)]
    #[derive(Copy, Clone, Default)]
    struct TestPx(u32);
    impl From<TestPx> for PremultipliedRgbaColor {
        fn from(p: TestPx) -> Self {
            Self {
                alpha: (p.0 >> 24) as u8,
                red: (p.0 >> 16) as u8,
                green: (p.0 >> 8) as u8,
                blue: p.0 as u8,
            }
        }
    }
    impl From<PremultipliedRgbaColor> for TestPx {
        fn from(c: PremultipliedRgbaColor) -> Self {
            Self(
                ((c.alpha as u32) << 24)
                    | ((c.red as u32) << 16)
                    | ((c.green as u32) << 8)
                    | (c.blue as u32),
            )
        }
    }
    impl TargetPixel for TestPx {
        fn blend(&mut self, color: PremultipliedRgbaColor) {
            let mut x = PremultipliedRgbaColor::from(*self);
            x.blend(color);
            *self = x.into();
        }
        fn from_rgb(r: u8, g: u8, b: u8) -> Self {
            Self(0xff00_0000 | ((r as u32) << 16) | ((g as u32) << 8) | (b as u32))
        }
        fn background() -> Self {
            Self(0)
        }
    }

    struct HeadlessPlatform {
        win: Rc<MinimalSoftwareWindow>,
        start: Instant,
    }
    impl Platform for HeadlessPlatform {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, PlatformError> {
            Ok(self.win.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.start.elapsed()
        }
    }

    fn downsample(src: &[TestPx], sw: usize, dw: usize, dh: usize) -> Vec<TestPx> {
        let mut out = vec![TestPx(0); dw * dh];
        for y in 0..dh {
            let r0 = (y * 2) * sw;
            let r1 = r0 + sw;
            for x in 0..dw {
                let sx = x * 2;
                let (p00, p10, p01, p11) = (src[r0 + sx].0, src[r0 + sx + 1].0, src[r1 + sx].0, src[r1 + sx + 1].0);
                let a = (((p00 >> 24) + (p10 >> 24) + (p01 >> 24) + (p11 >> 24) + 2) >> 2) & 0xff;
                let r = ((((p00 >> 16) & 0xff) + ((p10 >> 16) & 0xff) + ((p01 >> 16) & 0xff) + ((p11 >> 16) & 0xff) + 2) >> 2) & 0xff;
                let g = ((((p00 >> 8) & 0xff) + ((p10 >> 8) & 0xff) + ((p01 >> 8) & 0xff) + ((p11 >> 8) & 0xff) + 2) >> 2) & 0xff;
                let b = (((p00 & 0xff) + (p10 & 0xff) + (p01 & 0xff) + (p11 & 0xff) + 2) >> 2) & 0xff;
                out[y * dw + x] = TestPx((a << 24) | (r << 16) | (g << 8) | b);
            }
        }
        out
    }

    #[test]
    fn renders_all_five_overlay_states_at_correct_bounds() {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(HeadlessPlatform {
            win: win.clone(),
            start: Instant::now(),
        }))
        .unwrap();

        let ui = OverlayWindow::new().unwrap();
        let mut st = RuntimeState::new();
        ui.set_live_words(st.live_text.model_rc());
        for _ in 0..25 {
            st.wave.advance(1.0 / 60.0, 0.72);
        }

        let snap_dir = std::env::var("GRAIN_SNAP_DIR").ok();

        let render_frame = |name: Option<&str>, w: u32, h: u32, st: &mut RuntimeState| -> Vec<TestPx> {
            let rtl = st.strings.rtl;
            st.live_text.tick(&ui, rtl, Instant::now());
            slint::platform::update_timers_and_animations();
            win.request_redraw();
            let sw = (w * 2) as usize;
            let sh = (h * 2) as usize;
            let mut buf = vec![TestPx(0); sw * sh];
            win.draw_if_needed(|r| {
                r.render(&mut buf, sw);
            });
            let out = downsample(&buf, sw, w as usize, h as usize);
            if let (Some(ref dir), Some(fname)) = (&snap_dir, name) {
                let mut ppm = format!("P6\n{} {}\n255\n", w, h).into_bytes();
                for p in &out {
                    let a = (p.0 >> 24) as u8;
                    let r = ((p.0 >> 16) & 0xff) as u8;
                    let g = ((p.0 >> 8) & 0xff) as u8;
                    let b = (p.0 & 0xff) as u8;
                    let inv = 255u16.saturating_sub(a as u16);
                    ppm.push((r as u16 + (120 * inv) / 255).min(255) as u8);
                    ppm.push((g as u16 + (120 * inv) / 255).min(255) as u8);
                    ppm.push((b as u16 + (120 * inv) / 255).min(255) as u8);
                }
                let _ = std::fs::write(format!("{dir}\\{fname}.ppm"), ppm);
            }
            out
        };

        let render_case = |name: &str, w: u32, h: u32, ui: &OverlayWindow, st: &mut RuntimeState| -> Vec<TestPx> {
            win.set_size(PhysicalSize::new(w * 2, h * 2));
            win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
            win.dispatch_event(WindowEvent::Resized {
                size: LogicalSize::new(w as f32, h as f32),
            });
            sync_ui(ui, st);
            // Advance past transition duration (500ms) so animations and word fades settle.
            std::thread::sleep(Duration::from_millis(520));
            render_frame(Some(name), w, h, st)
        };

        let bottom_opaque_row = |img: &[TestPx], w: usize, h: usize| -> Option<usize> {
            (0..h)
                .rev()
                .find(|&y| (0..w).any(|x| (img[y * w + x].0 >> 24) > 200))
        };

        // 1. Compact dictation pill (266x50)
        st.presentation = OverlayStatePayload {
            visible: true,
            state: "recording".into(),
            ready: true,
            session_id: 1,
            app_icon_enabled: true,
            ..Default::default()
        };
        let compact = render_case("1_compact", 266, 50, &ui, &mut st);
        assert_eq!(compact[0].0 >> 24, 0, "compact corner must be transparent");
        assert!(compact.iter().filter(|p| (p.0 >> 24) > 200).count() > 4000);

        // 2. Live preview: start closed -> expand to 1 line -> grow to 2 lines -> 4 lines overflow.
        // Verify bottom edge stays locked (zero downward push / bounce) AND new words fade in smoothly.
        win.set_size(PhysicalSize::new(400 * 2, 120 * 2));
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
        win.dispatch_event(WindowEvent::Resized {
            size: LogicalSize::new(400.0, 120.0),
        });
        st.presentation = OverlayStatePayload {
            visible: true,
            state: "streaming".into(),
            ready: true,
            session_id: 2,
            app_icon_enabled: true,
            ..Default::default()
        };
        sync_ui(&ui, &mut st);
        std::thread::sleep(Duration::from_millis(260));
        let closed_streaming = render_frame(None, 400, 120, &mut st);
        let baseline_bottom = bottom_opaque_row(&closed_streaming, 400, 120).unwrap();
        assert_eq!(baseline_bottom, 119, "closed streaming pill must sit flush on bottom row");

        // 2a. First line arrives -> pill expands smoothly while bottom stays locked at 119.
        st.presentation.committed = "Hello, my name is Punit".into();
        sync_ui(&ui, &mut st);
        for step_ms in [60u64, 100, 180, 220] {
            std::thread::sleep(Duration::from_millis(step_ms));
            let frame = render_frame(None, 400, 120, &mut st);
            assert_eq!(
                bottom_opaque_row(&frame, 400, 120),
                Some(119),
                "bottom edge must never shift or bounce during 1-line expansion"
            );
        }
        // All 5 initial words should now be settled at opacity == 1.0.
        assert_eq!(st.live_text.placed.len(), 5);
        assert!(st.live_text.placed.iter().all(|w| (w.opacity - 1.0).abs() < 0.01));

        // 2b. Second line arrives -> settled words stay 1.0, new words fade in smoothly, bottom stays locked.
        st.presentation.committed = "Hello, my name is Punit and this is".into();
        st.presentation.tentative = "live preview in Slint".into();
        sync_ui(&ui, &mut st);
        assert!(
            st.live_text.placed[..5].iter().all(|w| (w.opacity - 1.0).abs() < 0.01),
            "previously settled words must remain at opacity 1.0"
        );
        assert!(
            st.live_text.placed[5..].iter().all(|w| w.opacity < 0.15),
            "newly arrived words must start faded out"
        );

        std::thread::sleep(Duration::from_millis(120));
        let midfade = render_frame(Some("2c_live_midfade"), 400, 120, &mut st);
        assert_eq!(
            bottom_opaque_row(&midfade, 400, 120),
            Some(119),
            "bottom edge must stay locked while growing from 1 to 2 lines (120ms)"
        );
        let first_new_opacity = st.live_text.placed[5].opacity;
        let last_new_opacity = st.live_text.placed.last().unwrap().opacity;
        assert!(
            first_new_opacity > 0.3 && first_new_opacity < 0.95,
            "new phrase set should be mid-fade at 120ms: {first_new_opacity}"
        );
        assert!(
            (last_new_opacity - first_new_opacity).abs() < 0.01,
            "all words in the incoming phrase set must fade in together: first={first_new_opacity}, last={last_new_opacity}"
        );

        std::thread::sleep(Duration::from_millis(450));
        let live = render_frame(Some("2_live_preview"), 400, 120, &mut st);
        assert_eq!(live[0].0 >> 24, 0, "live top-left corner must be transparent");
        assert_eq!(bottom_opaque_row(&live, 400, 120), Some(119));
        let bottom_row_opaque = live[400 * 100..400 * 118].iter().filter(|p| (p.0 >> 24) > 200).count();
        let text_area_bright = live[400 * 35..400 * 75]
            .iter()
            .filter(|p| ((p.0 >> 16) & 0xff) > 150)
            .count();
        assert!(bottom_row_opaque > 2000, "live control row must sit at bottom edge: {bottom_row_opaque}");
        assert!(text_area_bright > 100, "live preview text must be visible above control row: {text_area_bright}");

        // 2d. 4-line overflow test -> smooth scroll + top fade, bottom still locked at 119.
        st.presentation.committed = "Hello, my name is Punit and this is live preview in Slint which keeps growing smoothly across multiple lines without bouncing or glitching at the bottom edge of the card".into();
        st.presentation.tentative = "even when it scrolls".into();
        sync_ui(&ui, &mut st);
        std::thread::sleep(Duration::from_millis(520));
        let overflow = render_frame(Some("2d_live_overflow"), 400, 120, &mut st);
        assert_eq!(bottom_opaque_row(&overflow, 400, 120), Some(119));

        // 3. Dictionary offer (400x176) — buttons must sit in lower half!
        st.presentation = OverlayStatePayload {
            visible: true,
            state: "dictionary".into(),
            dictionary: Some(grain_overlay::protocol::DictionaryOfferPayload {
                id: 1,
                original: "Puneet".into(),
                corrected: "Punit".into(),
                remaining_ms: Some(10_000),
            }),
            ..Default::default()
        };
        let dict = render_case("3_dictionary", 400, 176, &ui, &mut st);
        let dict_bottom_white = dict[400 * 120..400 * 165]
            .iter()
            .filter(|p| ((p.0 >> 16) & 0xff) > 200)
            .count();
        assert!(dict_bottom_white > 1000, "dictionary primary Accept button must be visible: {dict_bottom_white}");

        // 4. Copy to clipboard offer (400x176) — buttons must sit in lower half!
        st.presentation = OverlayStatePayload {
            visible: true,
            state: "copy".into(),
            clipboard_offer: Some(grain_overlay::protocol::ClipboardOfferPayload {
                id: 2,
                remaining_ms: 10_000,
            }),
            ..Default::default()
        };
        let copy = render_case("4_clipboard", 400, 176, &ui, &mut st);
        let copy_bottom_white = copy[400 * 120..400 * 165]
            .iter()
            .filter(|p| ((p.0 >> 16) & 0xff) > 200)
            .count();
        assert!(copy_bottom_white > 1000, "clipboard primary Copy button must be visible: {copy_bottom_white}");

        // 5. Working pill (266x50)
        st.presentation = OverlayStatePayload {
            visible: true,
            state: "transcribing".into(),
            ..Default::default()
        };
        let _working = render_case("5_working", 266, 50, &ui, &mut st);

        // 6. Agent Listening Notch (300x24) — clean slim obsidian notch, no gradient,
        // with "Listening…" text and X icon optically vertically centered.
        win.set_size(PhysicalSize::new(300 * 2, 24 * 2));
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: 2.0 });
        win.dispatch_event(WindowEvent::Resized {
            size: LogicalSize::new(300.0, 24.0),
        });
        st.agent_active = true;
        st.agent_generation = 42;
        st.agent_phase = AgentNotchPhase::Listening;
        ui.set_mode(SharedString::from("agent_notch"));
        ui.set_agent_phase(SharedString::from("listening"));
        ui.set_agent_label(SharedString::from("Listening…"));
        ui.set_agent_expanded(true);
        std::thread::sleep(Duration::from_millis(460));
        let notch = render_frame(Some("6_agent_listening"), 300, 24, &mut st);
        assert_eq!(notch[300 * 23].0 >> 24, 0, "bottom-left corner must be rounded transparent");
        assert!(notch[150].0 >> 24 > 200, "top-center must be fused opaque");

        // Compute vertical centroid of bright foreground pixels for text (x=10..120) and X (x=265..295).
        let centroid_y = |x0: usize, x1: usize| -> f32 {
            let mut sum_y = 0.0_f32;
            let mut sum_w = 0.0_f32;
            for y in 2..22 {
                for x in x0..x1 {
                    let p = notch[y * 300 + x].0;
                    let r = ((p >> 16) & 0xff) as f32;
                    let g = ((p >> 8) & 0xff) as f32;
                    let b = (p & 0xff) as f32;
                    let lum = (r + g + b) / 3.0;
                    if lum > 45.0 {
                        sum_y += (y as f32) * lum;
                        sum_w += lum;
                    }
                }
            }
            assert!(sum_w > 0.0, "expected bright pixels in x={x0}..{x1}");
            sum_y / sum_w
        };
        let text_cy = centroid_y(10, 120);
        let close_cy = centroid_y(265, 295);
        assert!(
            (text_cy - 11.5).abs() <= 1.5,
            "Listening label should be vertically centered (~11.5px), got {text_cy:.2}"
        );
        assert!(
            (close_cy - 11.5).abs() <= 1.2,
            "Close X icon should be vertically centered (~11.5px), got {close_cy:.2}"
        );
    }
}
