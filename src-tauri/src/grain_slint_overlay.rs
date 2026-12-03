//! [GRAIN] Host supervisor and NDJSON IPC bridge for the resident native Slint
//! dictation overlay (`crates/grain-overlay`).
//!
//! Keeps all dictation-focused overlays (compact pill, live-preview expanding
//! card, working/loading states, copy-to-clipboard offer, add-to-dictionary
//! offer, and status/error notices) out of WebView2/WebKit (~1 MB resident RAM
//! on Windows vs ~150–250 MB for WebView2, with instant show and zero
//! idle-destroy cold start). Agent & Recall panels remain in WebView.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{self, SyncSender};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use grain_overlay::protocol::{
    AgentNotchPhase, ClipboardOfferPayload, DictionaryOfferPayload, HostMessage, OfferKind,
    OverlayAction, OverlayEdge, OverlayStatePayload, WindowPlacement,
};
use grain_overlay::wave::audio_amplitude;
use grain_sdk::PILL_ICON_PX;
use log::{debug, info, warn};
use tauri::AppHandle;

use crate::grain_overlay::OverlayPresentation;
use crate::notices::Notice;
use crate::settings::{self, OverlayPosition, OverlayStyle};

include!(concat!(env!("OUT_DIR"), "/overlay_translations.rs"));

#[cfg(windows)]
const OVERLAY_EXE: &str = "grain-overlay.exe";
#[cfg(not(windows))]
const OVERLAY_EXE: &str = "grain-overlay";

/// Bounded outbound queue so a slow or exiting worker can never accumulate RAM.
const CHANNEL_CAPACITY: usize = 64;

struct WorkerHandle {
    tx: SyncSender<HostMessage>,
    child: Child,
}

static WORKER: OnceLock<Mutex<Option<WorkerHandle>>> = OnceLock::new();
/// Resolved once: every overlay hook asks `is_active()`, several per stream
/// token, so a missing binary must not cost repeated filesystem probes.
static BINARY: OnceLock<Option<PathBuf>> = OnceLock::new();
/// Unexpected worker exits this run. After `MAX_CRASHES` the native overlay is retired
/// for this run and Handy's WebView overlay takes over, instead of respawning
/// a broken worker on every show.
static CRASHES: AtomicU32 = AtomicU32::new(0);
const MAX_CRASHES: u32 = 3;
static RETIRED: AtomicBool = AtomicBool::new(false);
/// True only while the dictation waveform is actively listening so audio
/// callbacks never serialize or wake the worker during Agent/idle/offer states.
static ACCEPT_MIC_LEVELS: AtomicBool = AtomicBool::new(false);

fn worker_slot() -> &'static Mutex<Option<WorkerHandle>> {
    WORKER.get_or_init(|| Mutex::new(None))
}

fn locate_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("GRAIN_OVERLAY_BIN") {
        let p = PathBuf::from(path);
        if p.is_file() {
            return Some(p);
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let sibling = dir.join(OVERLAY_EXE);
            if sibling.is_file() {
                return Some(sibling);
            }
            // Dev fallback: `src-tauri` builds into its own target dir while the
            // workspace crate builds into root `target/{debug,release}`.
            let profile = dir.file_name().and_then(|s| s.to_str()).unwrap_or("debug");
            for ancestor in dir.ancestors().skip(1).take(4) {
                let candidate = ancestor.join("target").join(profile).join(OVERLAY_EXE);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }

    if let Some(target_dir) = std::env::var_os("CARGO_TARGET_DIR") {
        let base = PathBuf::from(target_dir);
        for profile in if cfg!(debug_assertions) {
            ["debug", "release"]
        } else {
            ["release", "debug"]
        } {
            let candidate = base.join(profile).join(OVERLAY_EXE);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    None
}

fn binary() -> Option<&'static PathBuf> {
    // [GRAIN] Linux keeps the WebView pill and Agent notch: they sit above
    // other windows through gtk-layer-shell on Wayland, which a winit window
    // cannot do. Every caller falls back to the WebView when this is None.
    if cfg!(target_os = "linux") {
        return None;
    }
    BINARY
        .get_or_init(|| {
            let found = locate_binary();
            if found.is_none() {
                warn!(
                    "[GRAIN] native Slint overlay binary ({OVERLAY_EXE}) not found; \
                     falling back to WebView overlay"
                );
            }
            found
        })
        .as_ref()
}

/// True when the native Slint dictation overlay binary is available on this
/// installation (so Handy's WebView overlay path is bypassed).
pub fn is_active() -> bool {
    !RETIRED.load(Ordering::Relaxed) && binary().is_some()
}

fn build_configure_message(app: &AppHandle) -> HostMessage {
    let settings = settings::get_settings(app);
    let edge = match settings.overlay_position {
        OverlayPosition::Top => OverlayEdge::Top,
        OverlayPosition::Bottom => OverlayEdge::Bottom,
    };
    HostMessage::Configure {
        edge,
        hide_compact_close: settings.pill_hide_close_button,
        agent_notch_autohide: settings.agent_notch_autohide,
        strings: overlay_strings(),
    }
}

fn spawn_worker(app: &AppHandle) -> Option<WorkerHandle> {
    if RETIRED.load(Ordering::Relaxed) {
        return None;
    }
    let bin = binary()?;

    let mut cmd = Command::new(bin);
    cmd.stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(err) => {
            warn!("[GRAIN] failed to spawn Slint overlay ({}): {err}", bin.display());
            return None;
        }
    };

    let Some(mut stdin) = child.stdin.take() else {
        let _ = child.kill();
        return None;
    };
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        return None;
    };

    let (tx, rx) = mpsc::sync_channel::<HostMessage>(CHANNEL_CAPACITY);

    // Writer thread: serializes HostMessage lines to child stdin.
    std::thread::Builder::new()
        .name("grain-overlay-tx".into())
        .spawn(move || {
            while let Ok(msg) = rx.recv() {
                if let Ok(line) = serde_json::to_string(&msg) {
                    if writeln!(stdin, "{line}").is_err() || stdin.flush().is_err() {
                        break;
                    }
                }
            }
        })
        .ok();

    // Reader thread: dispatches OverlayAction lines from child stdout back into Grain.
    let app_for_reader = app.clone();
    std::thread::Builder::new()
        .name("grain-overlay-rx".into())
        .spawn(move || {
            let mut reader = BufReader::new(stdout);
            let mut line = String::new();
            loop {
                line.clear();
                match reader.read_line(&mut line) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let trimmed = line.trim();
                        if trimmed.is_empty() {
                            continue;
                        }
                        match serde_json::from_str::<OverlayAction>(trimmed) {
                            Ok(action) => handle_action(&app_for_reader, action),
                            Err(err) => debug!("[GRAIN] invalid overlay action JSON: {err}"),
                        }
                    }
                }
            }
        })
        .ok();

    let _ = tx.try_send(build_configure_message(app));
    info!("[GRAIN] native Slint dictation overlay started ({})", bin.display());    Some(WorkerHandle { tx, child })
}

fn handle_action(app: &AppHandle, action: OverlayAction) {
    match action {
        OverlayAction::Ready => {
            debug!("[GRAIN] native Slint dictation overlay ready");
        }
        OverlayAction::Cancel => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                crate::grain_overlay::overlay_cancel_internal(&handle);
            });
        }
        OverlayAction::ResolveDictionary { id, save } => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(err) =
                    crate::grain_overlay::resolve_dictionary_from_native(&handle, id, save)
                {
                    warn!("[GRAIN] dictionary suggestion save failed: {err}");
                    send_if_running(HostMessage::OfferFailed {
                        kind: OfferKind::Dictionary,
                        id,
                    });
                }
            });
        }
        OverlayAction::ResolveClipboard { id, copy } => {
            let handle = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Err(err) =
                    crate::paste_catch::resolve_clipboard_offer_from_native(&handle, id, copy)
                {
                    warn!("[GRAIN] clipboard offer copy failed: {err}");
                    send_if_running(HostMessage::OfferFailed {
                        kind: OfferKind::Clipboard,
                        id,
                    });
                }
            });
        }
        OverlayAction::AgentCancel { generation } => {
            crate::agent::cancel_from_native(app, generation);
        }
        OverlayAction::AgentPrewarm { generation } => {
            crate::agent::prewarm_from_native(app, generation);
        }
        OverlayAction::AgentOpen { generation } => {
            crate::agent::open_summon_from_native(app, generation);
        }
    }
}

/// Debug-log every lifecycle message (not the per-buffer mic levels), so an
/// overlay that appears or vanishes unexpectedly can be traced in the log.
fn trace(msg: &HostMessage) {
    let kind = match msg {
        HostMessage::MicLevel { .. } => return,
        HostMessage::Configure { .. } => "configure".to_string(),
        HostMessage::Show { state, .. } => format!("show {}", state.state),
        HostMessage::Update { state, .. } => format!("update {}", state.state),
        HostMessage::SetPlacement { .. } => "set_placement".to_string(),
        HostMessage::SetModelLoading { loading } => format!("model_loading {loading}"),
        HostMessage::OfferFailed { .. } => "offer_failed".to_string(),
        HostMessage::AgentNotch {
            phase, generation, ..
        } => format!("agent_notch {phase:?} #{generation}"),
        HostMessage::AgentNotchHide { immediate } => format!("agent_notch_hide immediate={immediate}"),
        HostMessage::Hide => "hide".to_string(),
        HostMessage::Shutdown => "shutdown".to_string(),
    };
    debug!("[GRAIN] slint overlay <- {kind}");
}

fn ensure_running_and_send(app: &AppHandle, msg: HostMessage) -> bool {
    trace(&msg);
    let mut guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref mut w) = *guard {
        if let Ok(Some(status)) = w.child.try_wait() {
            // The host owns every normal exit (`shutdown` clears the slot
            // first), so a worker found dead here crashed.
            *guard = None;
            let crashes = CRASHES.fetch_add(1, Ordering::Relaxed) + 1;
            warn!("[GRAIN] native Slint overlay exited unexpectedly ({status}), crash {crashes}");
            if crashes >= MAX_CRASHES {
                RETIRED.store(true, Ordering::Relaxed);
                ACCEPT_MIC_LEVELS.store(false, Ordering::Relaxed);
                warn!("[GRAIN] native Slint overlay retired for this run; using WebView overlay");
                return false;
            }
        }
    }
    if guard.is_none() {
        *guard = spawn_worker(app);
    }
    if let Some(ref w) = *guard {
        if w.tx.try_send(msg).is_ok() {
            return true;
        }
    }
    false
}

fn send_if_running(msg: HostMessage) {
    trace(&msg);
    let guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(ref w) = *guard {
        let _ = w.tx.try_send(msg);
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

fn to_payload(
    p: &OverlayPresentation,
    icon_rgba_b64: Option<&str>,
    icon_update: bool,
) -> OverlayStatePayload {
    let now = now_ms();
    OverlayStatePayload {
        visible: p.visible,
        state: p.state.clone(),
        ready: p.ready,
        session_id: p.session_id,
        prompt_recording: p.prompt_recording,
        app_icon_enabled: p.app_icon_enabled,
        icon_rgba_b64: if icon_update {
            icon_rgba_b64.map(str::to_owned)
        } else {
            None
        },
        icon_update,
        icon_width: PILL_ICON_PX as u32,
        icon_height: PILL_ICON_PX as u32,
        notice: p.notice.clone(),
        dictionary: p.dictionary.as_ref().map(|d| DictionaryOfferPayload {
            id: d.id,
            original: d.original.clone(),
            corrected: d.corrected.clone(),
            remaining_ms: d.expires_at_ms.map(|exp| exp.saturating_sub(now)),
        }),
        clipboard_offer: p.clipboard_offer.as_ref().map(|c| ClipboardOfferPayload {
            id: c.id,
            remaining_ms: c.expires_at_ms.saturating_sub(now),
        }),
        committed: p.committed.clone(),
        tentative: p.tentative.clone(),
        working: p.working,
        work_kind: p.work_kind.clone(),
    }
}

/// Start the resident Slint overlay worker when dictation overlays OR the Agent
/// notch are enabled; keep zero process/RAM overhead when both are disabled.
pub fn init(app: &AppHandle) {
    let s = settings::get_settings(app);
    if s.overlay_style == OverlayStyle::None && !s.agent_enabled {
        return;
    }
    let mut guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        *guard = spawn_worker(app);
    }
}

/// Push updated edge/close-button/language settings to the running worker.
pub fn sync_config(app: &AppHandle) {
    if !is_active() {
        return;
    }
    let s = settings::get_settings(app);
    if s.overlay_style == OverlayStyle::None && !s.agent_enabled {
        shutdown();
        return;
    }
    send_if_running(build_configure_message(app));
}

fn accepts_mic_levels(p: &OverlayPresentation) -> bool {
    p.visible
        && !p.working
        && matches!(p.state.as_str(), "recording" | "streaming")
        && p.dictionary.is_none()
        && p.clipboard_offer.is_none()
        && p.notice.is_none()
}

/// Monitor- and DPI-aware bounds for `state`, from Handy's placement geometry
/// (the cursor's monitor, its scale, Windows' text scale, the chosen edge).
fn placement_for(app: &AppHandle, state: &str) -> Option<WindowPlacement> {
    let (logical_width, logical_height) = crate::grain_overlay::confirmation_dimensions(state)
        .unwrap_or_else(|| crate::overlay::overlay_dimensions(state));

    #[cfg(windows)]
    {
        let monitor = crate::overlay::get_monitor_with_cursor(app)?;
        let scale = monitor.scale_factor();
        let text_scale = crate::overlay::windows_text_scale_factor();
        let (x, y, width, height) = crate::overlay::windows_overlay_bounds(
            *monitor.position(),
            *monitor.size(),
            scale,
            text_scale,
            logical_width,
            logical_height,
            settings::get_settings(app).overlay_position,
        );
        Some(WindowPlacement {
            physical: true,
            x,
            y,
            width: width.max(1) as u32,
            height: height.max(1) as u32,
            dpi_scale: scale as f32,
            text_scale: text_scale as f32,
        })
    }

    #[cfg(not(windows))]
    {
        let (x, y) =
            crate::overlay::calculate_overlay_position(app, logical_width, logical_height)?;
        Some(WindowPlacement {
            physical: false,
            x: x.round() as i32,
            y: y.round() as i32,
            width: logical_width.round().max(1.0) as u32,
            height: logical_height.round().max(1.0) as u32,
            dpi_scale: 1.0,
            text_scale: 1.0,
        })
    }
}

/// Show the overlay for `state` with the latest Grain presentation.
pub fn show(app: &AppHandle, state: &str) {
    if !is_active() {
        return;
    }
    if settings::get_settings(app).overlay_style == OverlayStyle::None {
        return;
    }
    let placement = placement_for(app, state);
    let (mut presentation, icon_b64) = crate::grain_overlay::snapshot_for_native(app);
    presentation.visible = true;
    if presentation.state.is_empty() || matches!(state, "recording" | "streaming" | "transcribing" | "processing" | "dictionary" | "copy") {
        presentation.state = state.to_string();
    }
    ACCEPT_MIC_LEVELS.store(accepts_mic_levels(&presentation), Ordering::Relaxed);
    let payload = to_payload(&presentation, icon_b64.as_deref(), true);
    let _ = ensure_running_and_send(
        app,
        HostMessage::Show {
            placement,
            state: payload,
        },
    );
}

/// Push a Grain presentation update (text, working, ready, prompt tint, icon, offers).
pub fn publish(
    presentation: &OverlayPresentation,
    icon_rgba_b64: Option<&str>,
    icon_update: bool,
) {
    if !is_active() {
        return;
    }
    ACCEPT_MIC_LEVELS.store(accepts_mic_levels(presentation), Ordering::Relaxed);
    let payload = to_payload(presentation, icon_rgba_b64, icon_update);
    send_if_running(HostMessage::Update {
        state: payload,
        placement: None,
    });
}

/// Show a Handy dictation notice (error/warning) using the localized title.
pub fn show_notice(app: &AppHandle, notice: &Notice, state: &str) {
    if !is_active() {
        return;
    }
    let settings = settings::get_settings(app);
    if settings.overlay_style == OverlayStyle::None {
        return;
    }
    let placement = placement_for(app, state);
    ACCEPT_MIC_LEVELS.store(false, Ordering::Relaxed);
    let tray_strings = crate::tray_i18n::get_tray_translations(Some(settings.app_language));
    let label = notice.code.tray_title(&tray_strings).to_string();
    let payload = OverlayStatePayload {
        visible: true,
        state: state.to_string(),
        notice: Some(label),
        ..Default::default()
    };
    let _ = ensure_running_and_send(
        app,
        HostMessage::Show {
            placement,
            state: payload,
        },
    );
}

/// Notify overlay of model load start/finish for the 2-second slow-load notice.
pub fn set_model_loading(loading: bool) {
    if !is_active() {
        return;
    }
    send_if_running(HostMessage::SetModelLoading { loading });
}

/// Reposition the overlay window when the placement setting changes.
pub fn reposition(app: &AppHandle) {
    if !is_active() {
        return;
    }
    let state = crate::grain_overlay::placement_state(app);
    if let Some(placement) = placement_for(app, state) {
        send_if_running(HostMessage::SetPlacement { placement });
    }
}

/// Forward mic amplitude (single RMS float, non-blocking) only while the
/// dictation waveform is actively listening.
pub fn emit_levels(levels: &[f32]) {
    if !ACCEPT_MIC_LEVELS.load(Ordering::Relaxed) || !is_active() {
        return;
    }
    let amplitude = audio_amplitude(levels);
    send_if_running(HostMessage::MicLevel { amplitude });
}

/// Compute top-center primary-monitor bounds for the 300x24 Agent listening notch,
/// matching `grain_notch_sliver.rs::measure` and `agent.rs::place_notch_at_text_scale`.
pub fn agent_notch_placement(app: &AppHandle) -> Option<WindowPlacement> {
    let monitor = app.primary_monitor().ok().flatten()?;
    let scale = monitor.scale_factor();
    let area = monitor.work_area();
    #[cfg(windows)]
    {
        let text_scale = crate::agent::windows_notch_text_scale();
        let zoom = scale * text_scale;
        let width = (300.0 * zoom).round().max(1.0) as u32;
        let height = (24.0 * zoom).round().max(1.0) as u32;
        let x = area.position.x + (area.size.width as i32 - width as i32) / 2;
        let y = area.position.y;
        Some(WindowPlacement {
            physical: true,
            x,
            y,
            width,
            height,
            dpi_scale: scale as f32,
            text_scale: text_scale as f32,
        })
    }
    #[cfg(not(windows))]
    {
        let logical_area_x = area.position.x as f64 / scale;
        let logical_area_y = area.position.y as f64 / scale;
        let logical_area_w = area.size.width as f64 / scale;
        Some(WindowPlacement {
            physical: false,
            x: (logical_area_x + (logical_area_w - 300.0) / 2.0).round() as i32,
            y: logical_area_y.round() as i32,
            width: 300,
            height: 24,
            dpi_scale: 1.0,
            text_scale: 1.0,
        })
    }
}

/// Show or update the native Slint Agent listening / working / speaking notch.
pub fn agent_notch_show(app: &AppHandle, phase: AgentNotchPhase, generation: u64, with_placement: bool) -> bool {
    if !is_active() {
        return false;
    }
    ACCEPT_MIC_LEVELS.store(false, Ordering::Relaxed);
    let placement = if with_placement {
        agent_notch_placement(app)
    } else {
        None
    };
    ensure_running_and_send(
        app,
        HostMessage::AgentNotch {
            phase,
            generation,
            placement,
        },
    )
}

/// Hide the native Slint Agent notch (`immediate: true` for seamless handoff to WebView).
pub fn agent_notch_hide(immediate: bool) {
    if !is_active() {
        return;
    }
    send_if_running(HostMessage::AgentNotchHide { immediate });
}

/// Hide the overlay with its smooth exit animation (worker stays resident at ~1 MB).
pub fn hide() {
    ACCEPT_MIC_LEVELS.store(false, Ordering::Relaxed);
    if !is_active() {
        return;
    }
    send_if_running(HostMessage::Hide);
}

/// Cleanly terminate the overlay worker (used on app exit or when OverlayStyle::None).
pub fn shutdown() {
    ACCEPT_MIC_LEVELS.store(false, Ordering::Relaxed);
    let mut guard = worker_slot().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(mut w) = guard.take() {
        let _ = w.tx.try_send(HostMessage::Shutdown);
        drop(w.tx);
        let _ = w.child.kill();
        let _ = w.child.wait();
    }
}
