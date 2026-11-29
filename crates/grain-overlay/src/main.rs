//! Resident native Slint overlay worker for Grain's dictation overlays.
//!
//! Reads newline-delimited JSON [`HostMessage`] commands on `stdin` and writes
//! [`OverlayAction`] events on `stdout`. When `stdin` closes (parent exit or
//! crash), the worker exits cleanly so no orphan process is left behind.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod platform_win;

use std::cell::RefCell;
use std::io::{self, BufRead, Write};
use std::rc::Rc;
use std::time::{Duration, Instant};

use grain_overlay::protocol::{
    HostMessage, OfferKind, OverlayAction, OverlayEdge, OverlayStatePayload, OverlayStrings,
    WindowPlacement,
};
use grain_overlay::wave::{bar_pixel_height, WaveField, BAR_COUNT};
use slint::{
    ComponentHandle, Image, LogicalPosition, LogicalSize, Model, ModelRc, PhysicalPosition,
    PhysicalSize, Rgba8Pixel, SharedPixelBuffer, SharedString, Timer, TimerMode, VecModel,
    WindowPosition, WindowSize,
};

slint::include_modules!();

/// Duration to wait for the exit fade before unmapping the native OS window.
const HIDE_ANIM_MS: u64 = 240;

#[derive(Clone, Copy, PartialEq, Eq)]
enum ActiveOffer {
    Clipboard(u32),
    Dictionary(u32),
}

struct RuntimeState {
    edge: OverlayEdge,
    hide_compact_close: bool,
    strings: OverlayStrings,
    presentation: OverlayStatePayload,
    model_loading: bool,
    model_load_started: Option<Instant>,
    slow_model_load: bool,
    amplitude: f32,
    wave: WaveField,
    last_session_id: u64,
    last_frame: Instant,
    spinner_phase: f32,
    pulse_phase: f32,
    elapsed_secs: u64,
    caret_on: bool,
    active_offer: Option<ActiveOffer>,
    offer_busy: bool,
    offer_failed: bool,
    countdown_started: Option<Instant>,
    countdown_total_ms: u64,
    window_visible: bool,
    hiding: bool,
    show_generation: u64,
    last_placement: Option<WindowPlacement>,
    wave_model: Rc<VecModel<f32>>,
    anim_timer: Timer,
    second_timer: Timer,
    hide_timer: Timer,
    slow_load_timer: Timer,
}

impl RuntimeState {
    fn new() -> Self {
        let wave_model = Rc::new(VecModel::from(vec![2.0_f32; BAR_COUNT]));
        Self {
            edge: OverlayEdge::Bottom,
            hide_compact_close: false,
            strings: OverlayStrings::default(),
            presentation: OverlayStatePayload::default(),
            model_loading: false,
            model_load_started: None,
            slow_model_load: false,
            amplitude: 0.0,
            wave: WaveField::new(),
            last_session_id: 0,
            last_frame: Instant::now(),
            spinner_phase: 0.0,
            pulse_phase: 0.0,
            elapsed_secs: 0,
            caret_on: true,
            active_offer: None,
            offer_busy: false,
            offer_failed: false,
            countdown_started: None,
            countdown_total_ms: 0,
            window_visible: false,
            hiding: false,
            show_generation: 0,
            last_placement: None,
            wave_model,
            anim_timer: Timer::default(),
            second_timer: Timer::default(),
            hide_timer: Timer::default(),
            slow_load_timer: Timer::default(),
        }
    }

    fn reset_wave(&mut self) {
        self.wave.reset();
        self.amplitude = 0.0;
        for i in 0..BAR_COUNT {
            self.wave_model.set_row_data(i, 2.0);
        }
    }

    fn needs_anim_timer(&self) -> bool {
        if !self.window_visible || self.hiding {
            return false;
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
        self.window_visible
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
    let pixels = buffer.make_mut_slice();
    for (px, chunk) in pixels.iter_mut().zip(bytes.chunks_exact(4)) {
        px.r = chunk[0];
        px.g = chunk[1];
        px.b = chunk[2];
        px.a = chunk[3];
    }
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
    if p.visible && p.dictionary.is_some() && p.clipboard_offer.is_none() {
        let dict = p.dictionary.as_ref().unwrap();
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
        if st.countdown_started.is_some() && st.countdown_total_ms > 0 {
            let elapsed = st.countdown_started.unwrap().elapsed().as_millis() as f32;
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
        if st.countdown_started.is_some() && st.countdown_total_ms > 0 {
            let elapsed = st.countdown_started.unwrap().elapsed().as_millis() as f32;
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
    ui.set_live_text(SharedString::from(live_text));
    ui.set_show_caret(is_streaming && live_open && !busy && !st.slow_model_load);
    ui.set_caret_on(st.caret_on);
    ui.set_timer_text(SharedString::from(format!(
        "{}:{:02}",
        st.elapsed_secs / 60,
        st.elapsed_secs % 60
    )));
    ui.set_shown(!st.hiding);
}

fn update_timers(ui_weak: &slint::Weak<OverlayWindow>, state_rc: &Rc<RefCell<RuntimeState>>) {
    let mut st = state_rc.borrow_mut();

    // 1. 60Hz animation timer (waveform / spinner / ready pulse / offer countdown)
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
                        for i in 0..BAR_COUNT {
                            let h = bar_pixel_height(st.wave.bars[i]);
                            st.wave_model.set_row_data(i, h);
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

    // 2. 525ms caret blink + 1s elapsed timer during live streaming
    if st.needs_second_timer() {
        if !st.second_timer.running() {
            let ui_w = ui_weak.clone();
            let st_rc = state_rc.clone();
            let half_tick = Rc::new(RefCell::new(false));
            st.second_timer
                .start(TimerMode::Repeated, Duration::from_millis(500), move || {
                    let Some(ui) = ui_w.upgrade() else {
                        return;
                    };
                    let mut st = st_rc.borrow_mut();
                    st.caret_on = !st.caret_on;
                    ui.set_caret_on(st.caret_on);
                    let mut flip = half_tick.borrow_mut();
                    *flip = !*flip;
                    if *flip && st.presentation.ready {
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
            strings,
        } => {
            let mut st = state_rc.borrow_mut();
            st.edge = edge;
            st.hide_compact_close = hide_compact_close;
            st.strings = strings;
            if st.window_visible {
                sync_ui(ui, &mut st);
            }
        }
        HostMessage::Show { placement, state } => {
            {
                let mut st = state_rc.borrow_mut();
                st.show_generation = st.show_generation.wrapping_add(1);
                st.hide_timer.stop();
                st.hiding = false;

                let is_new_capture = state.session_id != st.last_session_id
                    && matches!(state.state.as_str(), "recording" | "streaming");
                if is_new_capture || !st.window_visible {
                    st.last_session_id = state.session_id;
                    st.reset_wave();
                    st.elapsed_secs = 0;
                    st.caret_on = true;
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
                } else if let Some(p) = st.last_placement {
                    apply_placement(ui, p);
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
                if state.session_id != st.last_session_id
                    && matches!(state.state.as_str(), "recording" | "streaming")
                {
                    st.last_session_id = state.session_id;
                    st.reset_wave();
                    st.elapsed_secs = 0;
                    st.caret_on = true;
                }
                st.presentation = state;
                became_streaming = !was_streaming && st.presentation.state == "streaming";
                if let Some(p) = placement {
                    st.last_placement = Some(p);
                    apply_placement(ui, p);
                }
                sync_ui(ui, &mut st);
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
                if st.window_visible {
                    sync_ui(ui, &mut st);
                }
            }
            schedule_slow_load_check(ui_weak, state_rc);
        }
        HostMessage::OfferFailed { kind, id } => {
            let mut st = state_rc.borrow_mut();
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
        HostMessage::Hide => {
            let generation;
            {
                let mut st = state_rc.borrow_mut();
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
                    st.presentation.committed = String::new();
                    st.presentation.tentative = String::new();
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
    let ui_w = ui_weak.clone();
    std::thread::spawn(move || {
        let dispatch = |msg: HostMessage| {
            let ui_w = ui_w.clone();
            let _ = slint::invoke_from_event_loop(move || {
                if let Some(ui) = ui_w.upgrade() {
                    // Demo uses a global hook via callback below.
                    let _ = (ui, msg);
                }
            });
        };
        let _ = dispatch;
    });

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
    ui.set_wave_bars(ModelRc::from(state_rc.borrow().wave_model.clone()));

    // Wire user interaction callbacks back to host over stdout.
    {
        let st_rc = state_rc.clone();
        ui.on_cancel_clicked(move || {
            let _ = &st_rc;
            send_action(&OverlayAction::Cancel);
        });
    }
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
                    Ok(0) => {
                        // Parent closed stdin -> exit cleanly.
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
                    Err(_) => break,
                }
            }
        });

        send_action(&OverlayAction::Ready);
    }

    slint::run_event_loop_until_quit()?;
    Ok(())
}
