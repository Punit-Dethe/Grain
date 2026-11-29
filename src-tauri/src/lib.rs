//! Grain's composition root.
//!
//! LAYOUT (Handy Isolation phase 7): every Handy-derived module physically lives
//! in `src/handy/` and is declared here with `#[path = "handy/..."]`. The
//! attribute keeps their crate paths (`crate::actions`, `crate::managers::…`)
//! and, crucially, their FILE CONTENTS byte-unchanged — so they still diff
//! cleanly against upstream and upstream merges map into `handy/` by rename
//! detection. Grain-owned modules sit directly in `src/`.
//!
//! Rule of thumb for contributors: **don't add features inside `src/handy/`.**
//! That tree is upstream's, plus small marked `[GRAIN]` hooks. New Grain work
//! belongs in `src/` (see the `grain_*` modules) or in `crates/`.

mod action_exec; // [GRAIN] Phase 3 host executor — risk-gated prepare/confirm/execute over the action contract
#[path = "handy/actions.rs"]
mod actions;
mod agent; // [GRAIN] summoned voice-first AI window (Phase 7)
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
#[path = "handy/apple_intelligence.rs"]
mod apple_intelligence;
#[path = "handy/audio_feedback.rs"]
mod audio_feedback;
#[path = "handy/audio_toolkit/mod.rs"]
pub mod audio_toolkit;
#[path = "handy/autostart.rs"]
mod autostart;
mod bridge; // [GRAIN] Tauri-shell → headless DaemonEvent bus
mod capability; // [GRAIN] Capability Index V2 host wiring — Agent hot-set tool exposure + dispatch
#[path = "handy/catalog/mod.rs"]
mod catalog;
#[path = "handy/chinese_script.rs"]
mod chinese_script;
#[path = "handy/cli.rs"]
pub mod cli;
#[path = "handy/clipboard.rs"]
mod clipboard;
#[path = "handy/commands/mod.rs"]
mod commands;
mod context_bias; // [GRAIN] budgeted whisper decoder-prefix hotwords
mod context_detect; // [GRAIN] foreground app/site detection + three-stage prompt composition
mod context_screen; // [GRAIN] foreground-window image capture for the Agent's opt-in screen image
#[path = "handy/engine_supervisor/mod.rs"]
pub mod engine_supervisor;
mod grain_actions; // [GRAIN] Grain's shortcut actions (rolling, Native ASR, switcher, agent)
mod grain_audio_journal; // [GRAIN] bounded-RAM PCM backing for rolling sessions
mod grain_commands; // [GRAIN] Grain-only Tauri settings commands (moved out of shortcut/mod.rs)
mod grain_events;
mod grain_file_transcription; // [GRAIN] typed payloads for the webview event surface (see the module docs)
                              // [GRAIN] Multi-provider LLM client — Grain's rewrite of upstream's
                              // single-provider `llm_client.rs`. Upstream's file stays on disk untouched and
                              // UN-COMPILED (no `mod llm_client;`) so upstream merges land conflict-free;
                              // the alias keeps every `crate::llm_client::` path working.
mod grain_anthropic;
mod grain_audio;
mod grain_capture; // [GRAIN] shared first-sample readiness for owned capture callers
mod grain_dictation_routing; // [GRAIN] model-selected Dictation action resolution
mod grain_dictionary;
mod grain_engine;
mod grain_history_audio;
mod grain_llm_client;
mod grain_tool_schema; // [GRAIN] tool schemas a provider will accept (wire copy only)
mod grain_locale; // [GRAIN] locale-tag resolution, owned in Rust (was duplicated in TS)
mod grain_mcp; // [GRAIN] stateless hosted MCP development providers (2026-07-28 only)
mod grain_meet; // [GRAIN] Grain Meet: durable meeting sessions and processing
mod grain_recall_mcp; // [GRAIN] Recall MCP: AI app access switch + one-click connect
mod grain_app_route; // [GRAIN] open the main window on a page from the backend (Agent meeting links)
mod grain_recall_agent; // [GRAIN] Recall for the Agent: read-only meeting tools, in-process
mod grain_agent_canvas; // [GRAIN] generated views in the Agent chat (experiment)
mod grain_agent_history; // [GRAIN] the Agent notch's chats + mode
mod grain_agent_link; // [GRAIN] link buttons in Agent replies, opened by the host
mod grain_notch_sliver; // [GRAIN] native always-on Agent notch sliver (no WebView)
mod grain_onboarding; // [GRAIN] where a launching app lands: onboarding / permissions / app
mod grain_overlay; // [GRAIN] presentation adapter; handy/overlay.rs owns native window lifecycle
mod grain_slint_overlay; // [GRAIN] resident native Slint dictation overlay worker bridge
mod grain_post_process; // [GRAIN] multi-provider post-processing (rewrite of upstream's single-provider path)
mod grain_compiled_tools; // [GRAIN] registry of Agent tool providers compiled into Grain (Recall)
mod grain_tts; // [GRAIN] Agent talk-back: on-device Phonon TTS, loaded only while speaking
mod grain_models; // [GRAIN] extra STT models appended to the catalog (Fluid Speech Pro)
mod grain_model_files; // [GRAIN] pinned, verified files for Grain's own models (talk-back voice, Meet diarizer)

// [GRAIN] Settings facade over grain-core's owned AppContext — Grain's
// replacement for upstream's tauri-plugin-store `settings.rs`, which stays on
// disk UN-COMPILED (no `mod settings;`) so upstream's settings changes merge
// cleanly; port anything relevant into `crates/grain-core`. The alias keeps
// every `crate::settings::` path working.
mod grain_settings;
mod grain_shortcuts;
mod grain_theme; // [GRAIN] one resolved colour scheme for every surface (was localStorage)
mod grain_update; // [GRAIN] in-app update check/install over the signed release feed
mod grain_window_geometry; // [GRAIN] scale-aware main-window sizing within the desktop work area
#[path = "handy/helpers/mod.rs"]
mod helpers;
#[path = "handy/input.rs"]
mod input;
#[path = "handy/language_detection/mod.rs"]
mod language_detection;
#[path = "handy/languages.rs"]
mod languages;
#[path = "handy/notices.rs"]
mod notices;
mod paste_catch; // [GRAIN] safety net for a dictation paste that misses the text field
pub(crate) use grain_llm_client as llm_client;
#[path = "handy/overlay.rs"]
mod overlay;
pub(crate) use grain_settings as settings;
#[cfg(feature = "agent-harness")]
mod grain_agent_harness;
#[cfg(feature = "agent-harness")]
mod grain_agent_harness_mcp;
mod grain_llm_fallback;
mod grain_provider_commands;
mod grain_transcription;
#[path = "handy/managers/mod.rs"]
mod managers;
#[path = "handy/memory.rs"]
mod memory; // upstream #1846 glibc allocator tuning; compiled from handy/
mod net_diag; // [GRAIN] shared reqwest transport-error diagnostics (upstream #1823)
#[path = "handy/paste_tx/mod.rs"]
mod paste_tx;
mod pill_icon; // [GRAIN] pill identity — the foreground app's icon → pill
#[path = "handy/portable.rs"]
#[cfg(not(feature = "agent-harness"))]
pub mod portable;
#[cfg(feature = "agent-harness")]
pub use grain_agent_harness::portable;
#[cfg(target_os = "linux")]
#[path = "handy/primary_selection.rs"]
mod primary_selection;
mod prompt_record; // [GRAIN] Prompt Record: split content vs spoken AI instruction at the shortcut mark
mod rolling; // [GRAIN] Parakeet TDT Flow capture and scheduling service
#[path = "handy/secure_input.rs"]
mod secure_input;
#[path = "handy/shortcut/mod.rs"]
mod shortcut;
#[path = "handy/signal_handle.rs"]
mod signal_handle;
mod surface_watch; // [GRAIN] follow the foreground app mid-session
mod tdt_flow; // [GRAIN] capability-gated stateless TDT window adapter/accumulator
#[path = "handy/transcription_coordinator.rs"]
mod transcription_coordinator;
#[path = "handy/transcription_hook.rs"]
mod transcription_hook;
#[path = "handy/tray.rs"]
mod tray;
#[path = "handy/tray_i18n.rs"]
mod tray_i18n;
#[path = "handy/utils.rs"]
mod utils;
#[path = "handy/webkit_renderer.rs"]
pub mod webkit_renderer;

pub use cli::CliArgs;
pub use utils::env_flag_enabled;

#[cfg(all(debug_assertions, not(feature = "agent-harness")))]
mod grain_agent_probe;

#[cfg(debug_assertions)]
#[cfg(any(test, not(feature = "agent-harness")))]
use specta_typescript::{BigIntExportBehavior, Typescript};
use tauri_specta::{collect_commands, collect_events, Builder};
#[cfg(target_os = "linux")]
pub use utils::apply_handy_gdk_backend;
#[cfg(target_os = "linux")]
pub use utils::{disable_gamescope_wsi_layer, gamescope_wsi_disabled_by_handy};

use env_filter::Builder as EnvFilterBuilder;
use managers::audio::AudioRecordingManager;
use managers::history::HistoryManager;
use managers::model::ModelManager;
use managers::transcription::TranscriptionManager;
use managers::transcription_jobs::TranscriptionJobManager;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Arc;
use tauri::image::Image;

// Global static to allow tray "Quit" to bypass prevent_exit
pub static INTENTIONAL_QUIT: AtomicBool = AtomicBool::new(false);
pub use transcription_coordinator::TranscriptionCoordinator;

use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Listener, Manager};
use tauri_plugin_autostart::MacosLauncher;
use tauri_plugin_log::{Builder as LogBuilder, RotationStrategy, Target, TargetKind};

use crate::settings::get_settings;

// Global atomic to store the file log level filter
// We use u8 to store the log::LevelFilter as a number
pub static FILE_LOG_LEVEL: AtomicU8 = AtomicU8::new(log::LevelFilter::Debug as u8);

/// When `true`, log records are also forwarded to the webview via the
/// `log://log` event for the shared live log viewer. Gated on debug or extension
/// developer mode, so normal runs never broadcast log records (which can
/// include file paths or transcribed text) onto the frontend event bus.
pub static WEBVIEW_LOG_STREAMING: AtomicBool = AtomicBool::new(false);

/// Reconcile the shared live-log stream after either of its owning settings
/// changes. Kept here so the upstream-derived Debug toggle needs only a marked
/// Grain hook and cannot accidentally turn off an active extension console.
pub fn refresh_webview_log_streaming(app: &AppHandle) {
    let current = settings::get_settings(app);
    WEBVIEW_LOG_STREAMING.store(
        current.debug_mode || (cfg!(feature = "agent-harness") && current.extension_developer_mode),
        Ordering::Relaxed,
    );
}

fn level_filter_from_u8(value: u8) -> log::LevelFilter {
    match value {
        0 => log::LevelFilter::Off,
        1 => log::LevelFilter::Error,
        2 => log::LevelFilter::Warn,
        3 => log::LevelFilter::Info,
        4 => log::LevelFilter::Debug,
        5 => log::LevelFilter::Trace,
        _ => log::LevelFilter::Trace,
    }
}

fn build_console_filter() -> env_filter::Filter {
    let mut builder = EnvFilterBuilder::new();

    match std::env::var("RUST_LOG") {
        Ok(spec) if !spec.trim().is_empty() => {
            if let Err(err) = builder.try_parse(&spec) {
                log::warn!(
                    "Ignoring invalid RUST_LOG value '{}': {}. Falling back to info-level console logging",
                    spec,
                    err
                );
                builder.filter_level(log::LevelFilter::Info);
            }
        }
        _ => {
            builder.filter_level(log::LevelFilter::Info);
        }
    }

    builder.build()
}

/// [GRAIN] Build the main settings window (hidden). Built only when it is
/// about to be shown (`show_main_window`) and destroyed again when it is
/// closed, so an idle Grain pays for no settings WebView. Sets the portable
/// data_directory like the original setup did.
fn build_main_window(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let monitor = app
        .primary_monitor()
        .ok()
        .flatten()
        // Wayland compositors may expose monitors without designating a primary.
        .or_else(|| app.available_monitors().ok()?.into_iter().next());
    let size = monitor
        .map(|monitor| {
            let work_area = monitor.work_area();
            grain_window_geometry::main_window_size(
                work_area.size.width,
                work_area.size.height,
                monitor.scale_factor(),
                cfg!(target_os = "macos"),
            )
        })
        .unwrap_or_default();
    let mut win_builder =
        tauri::WebviewWindowBuilder::new(app, "main", tauri::WebviewUrl::App("/".into()))
            .title("Grain")
            // [GRAIN] Keep the canonical size on larger displays, but clamp
            // BOTH the opening size and minimum to the scaled work area. A
            // minimum taller than the desktop defeats native overflow handling
            // and can put onboarding's Continue button below the taskbar.
            .inner_size(size.width, size.height)
            .min_inner_size(size.min_width, size.min_height)
            .prevent_overflow()
            .center()
            .resizable(true)
            // [GRAIN] Custom themed title bar: drop the native OS frame and let
            // the webview own the top strip (drag region + minimize/maximize/
            // close), styled in Grain's paper/ink/dither language. macOS keeps
            // its overlay traffic-light buttons instead of a custom frame.
            .maximizable(true)
            // [GRAIN] Turn OFF the webview's OS-level drag-and-drop handler.
            // With it on (Tauri's default), WebView2 intercepts every drag over
            // the window to offer native file-drop, and those events never reach
            // the DOM — so HTML5 drag-and-drop silently dies. That is what stopped
            // notes being dragged into folders in the Notes rail. Grain listens to
            // no `tauri://drag-drop` event, so nothing is lost by disabling it and
            // in-app dragging works again.
            .disable_drag_drop_handler()
            .decorations(cfg!(target_os = "macos"));

    // [GRAIN] Windows/Linux: OPAQUE frameless window. We tried a transparent
    // window so the React card's `rounded-[36px]` could be the window edge, but
    // on a large always-visible main window that produces a translucent corner
    // halo + a faint WebView2 edge outline (inherent to transparent WebView2
    // compositing). Instead keep the window opaque and let Windows 11 round +
    // clip the real window via DWM (see apply_window_corner_rounding below) —
    // pixel-crisp corners, no translucency, no compositing overhead. Windows 10
    // (no DWM corner support) gets square corners, consistent with other apps.
    // macOS keeps native decorations + vibrancy.
    #[cfg(not(target_os = "macos"))]
    {
        win_builder = win_builder.transparent(false);
    }

    win_builder = win_builder.visible(false);

    if let Some(data_dir) = portable::data_dir() {
        win_builder = win_builder.data_directory(data_dir.join("webview"));
    }

    let window = win_builder.build()?;

    // [GRAIN] Handy's WebView2 accelerator fix at Grain's builder.
    #[cfg(target_os = "windows")]
    let _ = window.with_webview(|webview| unsafe {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        use windows::core::Interface;
        let result = webview
            .controller()
            .CoreWebView2()
            .and_then(|core| core.Settings())
            .and_then(|settings| settings.cast::<ICoreWebView2Settings3>())
            .and_then(|settings| settings.SetAreBrowserAcceleratorKeysEnabled(false));
        if let Err(error) = result {
            log::warn!("Failed to disable WebView2 browser accelerators: {error}");
        }
    });

    // [GRAIN] On Windows 11, restore the OS default corner preference so the
    // window gets Windows 11's natural subtle rounding, clipped cleanly at the
    // real window frame with no CSS compositing artifacts.
    #[cfg(target_os = "windows")]
    apply_window_corner_rounding(&window);

    Ok(window)
}

/// [GRAIN] Windows 11: force the OS window corner preference to `DWMWCP_ROUND`.
///
/// This lets Windows 11 apply its natural subtle window corner rounding, clipped
/// at the real window frame — pixel-crisp, no CSS compositing overhead, no dark
/// corner halo. Falls back gracefully on Windows 10 (no-op).
///
/// Silently no-ops on any call that fails — corner style is cosmetic.
#[cfg(target_os = "windows")]
fn apply_window_corner_rounding(window: &tauri::WebviewWindow) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
    };

    let hwnd = match window.hwnd() {
        Ok(h) => HWND(h.0 as *mut _),
        Err(e) => {
            log::warn!("[GRAIN] could not get main window HWND for corner preference: {e}");
            return;
        }
    };
    // DWMWCP_ROUND == 2: force rounding on borderless windows (Win11).
    let preference = DWMWCP_ROUND.0;
    unsafe {
        match DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &preference as *const _ as *const _,
            std::mem::size_of::<i32>() as u32,
        ) {
            Ok(()) => {}
            Err(e) => log::debug!("[GRAIN] DWM corner preference not applied (likely Win10): {e}"),
        }
    }
}

fn show_main_window(app: &AppHandle) {
    #[cfg(target_os = "macos")]
    {
        if let Err(e) = app.set_activation_policy(tauri::ActivationPolicy::Regular) {
            log::error!("Failed to set activation policy to Regular: {}", e);
        }
    }
    // [GRAIN] The window exists only while it is open: closing destroys it,
    // so every reopen path (tray, single-instance, macOS Reopen) builds it
    // here. The open pays a WebView start; idle pays nothing.
    let main_window = match app.get_webview_window("main") {
        Some(w) => w,
        None => match build_main_window(app) {
            Ok(w) => w,
            Err(e) => {
                log::error!("Failed to recreate main window: {}", e);
                return;
            }
        },
    };

    if let Err(e) = main_window.unminimize() {
        log::error!("Failed to unminimize webview window: {}", e);
    }
    if let Err(e) = main_window.show() {
        log::error!("Failed to show webview window: {}", e);
    }
    if let Err(e) = main_window.set_focus() {
        log::error!("Failed to focus webview window: {}", e);
    }
}

#[allow(unused_variables)]
fn should_force_show_permissions_window(app: &AppHandle) -> bool {
    #[cfg(target_os = "windows")]
    {
        let model_manager = app.state::<Arc<ModelManager>>();
        let has_downloaded_models = model_manager
            .get_available_models()
            .iter()
            .any(|model| model.is_downloaded);

        if !has_downloaded_models {
            return false;
        }

        let status = commands::audio::get_windows_microphone_permission_status();
        if status.supported && status.overall_access == commands::audio::PermissionAccess::Denied {
            log::info!(
                "Windows microphone permissions are denied; forcing main window visible for onboarding"
            );
            return true;
        }
    }

    false
}

fn initialize_core_logic(app_handle: &AppHandle) {
    // Note: Enigo (keyboard/mouse simulation) is NOT initialized here.
    // The frontend is responsible for calling the `initialize_enigo` command
    // after onboarding completes. This avoids triggering permission dialogs
    // on macOS before the user is ready.

    // Initialize the managers. The audio recorder receives the streaming router
    // explicitly, so always-on microphone startup can wire Native ASR frames
    // even before Tauri state is populated.
    let model_manager =
        Arc::new(ModelManager::new(app_handle).expect("Failed to initialize model manager"));
    let transcription_manager = Arc::new(
        TranscriptionManager::new(app_handle, model_manager.clone())
            .expect("Failed to initialize transcription manager"),
    );
    let recording_manager = Arc::new(
        AudioRecordingManager::new(app_handle, transcription_manager.stream_router())
            .expect("Failed to initialize recording manager"),
    );
    let history_manager =
        Arc::new(HistoryManager::new(app_handle).expect("Failed to initialize history manager"));

    // [GRAIN] Serve only our recordings through the asset protocol. This avoids
    // copying full WAV files into JS without restoring Handy's unrestricted scope,
    // and follows the portable recordings directory when portable mode is on.
    if let Err(error) = app_handle
        .asset_protocol_scope()
        .allow_directory(history_manager.recordings_dir(), false)
    {
        log::error!("Failed to allow history recordings for playback: {error}");
    }

    // Apply accelerator preferences before any model loads

    // Add managers to Tauri's managed state
    app_handle.manage(recording_manager.clone());
    app_handle.manage(model_manager.clone());
    app_handle.manage(transcription_manager.clone());
    app_handle.manage(history_manager.clone());
    app_handle.manage(TranscriptionJobManager::new(app_handle));
    app_handle.manage(tray::TrayState::new());
    // [GRAIN] Flow owns capture scheduling but no model engine. Its serial worker
    // leases the shared TranscriptionManager model for stateless Parakeet TDT
    // windows, keeping one resident model across Batch/Flow/Native ASR.
    let rolling_transcriber = Arc::new(rolling::RollingTranscriber::new(
        transcription_manager.clone(),
    ));
    app_handle.manage(rolling_transcriber);
    app_handle.manage(grain_overlay::OverlayContext::default());
    overlay::update_overlay_enabled_cache(
        settings::get_settings(&app_handle).overlay_style != settings::OverlayStyle::None,
    );
    // [GRAIN] Start the resident low-RAM native Slint dictation overlay worker
    // (1 MB RAM on Windows, instant show without idle-destroy cold start).
    // Agent & Recall overlays stay in WebView.
    grain_slint_overlay::init(&app_handle);
    // [GRAIN] Fallback when native Slint binary is absent: WebView overlay is
    // built on demand (Windows/Linux) or resident NSPanel (macOS).
    #[cfg(target_os = "macos")]
    if !grain_slint_overlay::is_active() {
        overlay::create_recording_overlay(&app_handle);
    }
    // [GRAIN] One shared reqwest::Client for outbound AI text requests.
    // reqwest::Client is designed to be cloned/shared — it manages a connection pool,
    // TLS sessions, and keep-alive internally. Building one per request throws all of
    // that away. Centralising here means every provider call reuses connections.
    let shared_http_client = reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(120))
        .build()
        .expect("failed to build shared HTTP client");
    app_handle.manage(shared_http_client);
    // [GRAIN] MCP is a development integration layer with its own reqwest 0.13
    // pool (the official rmcp v3 transport). It creates no connection until a
    // provider is explicitly connected/tested and holds no service at idle.
    app_handle.manage(grain_mcp::McpHttpClient::build().expect("failed to build MCP HTTP client"));
    app_handle.manage(grain_mcp::connections::State::default());
    // [GRAIN] Agent: holds the selection captured at summon time until the window
    // reads it on mount. The window itself is created on demand and destroyed on close.
    app_handle.manage(agent::AgentState::default());
    // [GRAIN] The resting notch sliver (native, Windows): hover it to open the Agent.
    grain_notch_sliver::sync(app_handle);
    // [GRAIN] Paste Catch: empty at idle — it only holds anything between a
    // confirmed missed paste and the moment the clipboard is handed back.
    app_handle.manage(paste_catch::PasteCatchState::default());

    // Note: Shortcuts are NOT initialized here.
    // The frontend is responsible for calling the `initialize_shortcuts` command
    // after permissions are confirmed (on macOS) or after onboarding completes.
    // This matches the pattern used for Enigo initialization.

    // Set up signal handlers for toggling transcription. On Linux, SIGUSR1 is
    // deliberately not handled — it belongs to WebKitGTK's garbage collector
    // (#1660) — see signal_handle.rs.
    #[cfg(unix)]
    signal_handle::setup_signal_handler(app_handle.clone());

    // [GRAIN] Launch policy is chosen before run(); never demote an activated
    // application during setup just because start-hidden is selected.
    // Get the current theme to set the appropriate initial icon
    let initial_theme = tray::get_current_theme(app_handle);

    // Choose the appropriate initial icon based on theme
    let initial_icon_path = tray::get_icon_path(initial_theme, tray::TrayIconState::Idle, false);

    let mut tray_builder = TrayIconBuilder::with_id("handy")
        .icon(
            Image::from_path(
                app_handle
                    .path()
                    .resolve(initial_icon_path, tauri::path::BaseDirectory::Resource)
                    .unwrap(),
            )
            .unwrap(),
        )
        .tooltip(tray::tray_tooltip())
        .icon_as_template(true);

    // Windows notification-area convention: left click opens the app, right click
    // shows the menu. Elsewhere (macOS menu bar, Linux) the menu stays on left click.
    #[cfg(target_os = "windows")]
    {
        tray_builder = tray_builder
            .show_menu_on_left_click(false)
            .on_tray_icon_event(|tray, event| {
                use tauri::tray::{MouseButton, MouseButtonState, TrayIconEvent};
                let opens_window = matches!(
                    event,
                    TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        ..
                    } | TrayIconEvent::DoubleClick {
                        button: MouseButton::Left,
                        ..
                    }
                );
                if opens_window {
                    show_main_window(tray.app_handle());
                }
            });
    }
    #[cfg(not(target_os = "windows"))]
    {
        tray_builder = tray_builder.show_menu_on_left_click(true);
    }

    let tray = tray_builder
        .on_menu_event(|app, event| match event.id.as_ref() {
            "settings" => {
                show_main_window(app);
            }
            "secure_input_warning" => {
                // Full explanation lives in the settings-window banner
                show_main_window(app);
            }
            "notice" => {
                show_main_window(app);
            }
            "copy_last_transcript" => {
                tray::copy_last_transcript(app);
            }
            "unload_model" => {
                let transcription_manager = app.state::<Arc<TranscriptionManager>>();
                if let Err(error) = transcription_manager.ensure_model_unlocked() {
                    log::warn!("{error}");
                    return;
                }
                if !transcription_manager.is_model_loaded() {
                    log::warn!("No model is currently loaded.");
                    return;
                }
                match transcription_manager.unload_model() {
                    Ok(()) => log::info!("Model unloaded via tray."),
                    Err(e) => log::error!("Failed to unload model via tray: {}", e),
                }
            }
            "cancel" => {
                use crate::utils::cancel_current_operation;

                // Use centralized cancellation that handles all operations
                cancel_current_operation(app);
            }
            "quit" => {
                INTENTIONAL_QUIT.store(true, Ordering::Relaxed);
                app.exit(0);
            }
            id if id.starts_with("model_select:") => {
                let model_id = id.strip_prefix("model_select:").unwrap().to_string();
                let current_model = settings::get_settings(app).selected_model;
                if model_id == current_model {
                    return;
                }
                let app_clone = app.clone();
                std::thread::spawn(move || {
                    match commands::models::switch_active_model(&app_clone, &model_id) {
                        Ok(()) => {
                            log::info!("Model switched to {} via tray.", model_id);
                        }
                        Err(e) => {
                            log::error!("Failed to switch model via tray: {}", e);
                        }
                    }
                    tray::update_tray_menu(&app_clone);
                });
            }
            id if id.starts_with("language_select:") => {
                let language = id.strip_prefix("language_select:").unwrap().to_string();
                if let Err(e) =
                    shortcut::change_selected_language_setting(app.clone(), language.clone())
                {
                    log::error!("Failed to switch language via tray: {}", e);
                    return;
                }
                log::info!("Language switched to {} via tray.", language);
                tray::rebuild_tray_menu(app);
            }
            _ => {}
        })
        .build(app_handle)
        .unwrap();
    app_handle.manage(tray);

    // Initialize tray menu with idle state
    utils::update_tray_menu(app_handle);

    // Apply show_tray_icon setting
    let settings = settings::get_settings(app_handle);
    if !settings.show_tray_icon {
        tray::set_tray_visibility(app_handle, false);
    }

    // Refresh tray menu when model state changes
    let app_handle_for_listener = app_handle.clone();
    app_handle.listen("model-state-changed", move |event| {
        tray::update_tray_menu(&app_handle_for_listener);
        // [GRAIN] Forward model loading transitions to the native Slint overlay.
        if let Ok(val) = serde_json::from_str::<serde_json::Value>(event.payload()) {
            match val.get("event_type").and_then(|v| v.as_str()) {
                Some("loading_started") => grain_slint_overlay::set_model_loading(true),
                Some("loading_completed" | "loading_failed") => {
                    grain_slint_overlay::set_model_loading(false);
                }
                _ => {}
            }
        }
    });
    // [GRAIN] Forward Handy's streaming text/phase events to the native Slint overlay
    // without touching handy/managers/transcription.rs.
    {
        let handle = app_handle.clone();
        app_handle.listen("stream-text-event", move |event| {
            if let Ok(payload) =
                serde_json::from_str::<managers::transcription::StreamTextEvent>(event.payload())
            {
                grain_slint_overlay::on_stream_text(
                    &handle,
                    &payload.committed,
                    &payload.tentative,
                );
            }
        });
    }
    {
        let handle = app_handle.clone();
        app_handle.listen("stream-phase-event", move |event| {
            if let Ok(payload) =
                serde_json::from_str::<managers::transcription::StreamPhaseEvent>(event.payload())
            {
                let working = matches!(
                    payload.phase,
                    managers::transcription::StreamPhase::Working
                );
                let kind = payload.kind.map(|k| match k {
                    managers::transcription::StreamWorkKind::Transcribing => "transcribing",
                    managers::transcription::StreamWorkKind::Polishing => "polishing",
                });
                grain_slint_overlay::on_stream_phase(&handle, working, kind);
            }
        });
    }
    {
        let handle = app_handle.clone();
        app_handle.listen("settings-changed", move |_| {
            grain_slint_overlay::sync_config(&handle);
        });
    }
    // A download or delete can change what the language submenu offers (the
    // language detector arriving makes Auto usable).
    for event in ["model-download-complete", "model-deleted"] {
        let app_handle_for_listener = app_handle.clone();
        app_handle.listen(event, move |_| {
            tray::update_tray_menu(&app_handle_for_listener);
        });
    }

    // Apply the autostart preference (SMAppService login item on macOS 13+,
    // tauri-plugin-autostart elsewhere)
    #[cfg(not(feature = "agent-harness"))]
    autostart::apply_autostart(app_handle, settings.autostart_enabled);

    // Shared recording overlay is created once during main-thread setup.
}

/// [GRAIN] Async: the main window may need building, and building a window
/// inside a sync command deadlocks on Windows.
#[tauri::command]
#[specta::specta]
async fn show_main_window_command(app: AppHandle) -> Result<(), String> {
    show_main_window(&app);
    Ok(())
}

fn should_prevent_tray_exit(code: Option<i32>, no_tray: bool, intentional_quit: bool) -> bool {
    code != Some(tauri::RESTART_EXIT_CODE) && !no_tray && !intentional_quit
}

fn should_show_main_window_on_launch(
    show_after_update: bool,
    force_show_permissions: bool,
    start_hidden: bool,
    tray_available: bool,
) -> bool {
    show_after_update || force_show_permissions || !start_hidden || !tray_available
}

/// Convert an unexpected panic on the headless worker into a normal CLI
/// failure. Without this guard the Tauri event loop remains alive after the
/// worker exits, leaving `--transcribe-file` hung indefinitely.
fn run_headless_guarded<F>(operation: F) -> i32
where
    F: FnOnce() -> i32,
{
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(operation)) {
        Ok(code) => code,
        Err(payload) => {
            let message = if let Some(message) = payload.downcast_ref::<&str>() {
                (*message).to_string()
            } else if let Some(message) = payload.downcast_ref::<String>() {
                message.clone()
            } else {
                "unknown panic".to_string()
            };
            eprintln!("error: headless transcription panicked: {message}");
            1
        }
    }
}

#[cfg(test)]
mod headless_guard_tests {
    use super::{
        run_headless_guarded, should_prevent_tray_exit, should_show_main_window_on_launch,
    };

    #[test]
    fn preserves_normal_exit_codes() {
        assert_eq!(run_headless_guarded(|| 2), 2);
    }

    #[test]
    fn converts_worker_panics_to_runtime_failures() {
        assert_eq!(run_headless_guarded(|| panic!("simulated failure")), 1);
    }

    #[test]
    fn updater_restart_bypasses_tray_keep_alive() {
        assert!(!should_prevent_tray_exit(
            Some(tauri::RESTART_EXIT_CODE),
            false,
            false
        ));
        assert!(should_prevent_tray_exit(None, false, false));
    }

    #[test]
    fn post_update_launch_overrides_start_hidden_once() {
        assert!(should_show_main_window_on_launch(true, false, true, true));
        assert!(!should_show_main_window_on_launch(false, false, true, true));
        assert!(should_show_main_window_on_launch(false, false, true, false));
    }
}

/// Headless one-shot transcription for the `--transcribe-file` / `--list-devices`
/// path. Drives the same `TranscriptionManager::transcribe` the app uses; no
/// mic, no VAD, no download. Returns a process exit code (0 ok, 1 runtime
/// failure, 2 bad input/usage).
fn run_headless_transcription(app: &AppHandle, args: &CliArgs) -> i32 {
    use std::time::Instant;

    // --list-devices: print the registered transcribe-cpp compute devices and
    // exit. Pass an index here to --device-index.
    if args.list_devices {
        println!("transcribe-cpp compute devices:");
        let manager = app.state::<Arc<TranscriptionManager>>();
        match managers::transcription::describe_compute_devices(&manager) {
            Ok(devices) => {
                for device in devices {
                    println!("  {}", device);
                }
            }
            Err(error) => {
                eprintln!("Cannot list compute devices: {error}");
                return 1;
            }
        }
        if args.transcribe_file.is_none() {
            return 0;
        }
    }

    // --list-models: print the model registry (catalog + on-disk + custom) with
    // their ids — the same ids `--model` accepts — then exit. `--json` emits the
    // full ModelInfo array for scripting.
    if args.list_models {
        let model_manager = app.state::<Arc<ModelManager>>();
        let models = model_manager.get_available_models();
        if args.json {
            match serde_json::to_string_pretty(&models) {
                Ok(s) => println!("{}", s),
                Err(e) => {
                    eprintln!("error: failed to serialize models: {}", e);
                    return 1;
                }
            }
        } else if models.is_empty() {
            println!("No models available.");
        } else {
            println!("Available models (\u{2713} = installed):");
            let width = models.iter().map(|m| m.id.len()).max().unwrap_or(0);
            for m in &models {
                let mark = if m.is_downloaded { "\u{2713}" } else { " " };
                let rec = if m.is_recommended {
                    "  [recommended]"
                } else {
                    ""
                };
                println!(
                    "  {}  {:<width$}  {}{}",
                    mark,
                    m.id,
                    m.name,
                    rec,
                    width = width
                );
            }
        }
        if args.transcribe_file.is_none() {
            return 0;
        }
    }

    let Some(wav) = args.transcribe_file.clone() else {
        return 0;
    };

    // read_wav_samples reads 16-bit int samples and does no validation; the app
    // only ever saves 16 kHz mono 16-bit PCM, so reject anything else rather than
    // transcribe garbage / mis-time / mis-decode.
    match hound::WavReader::open(&wav) {
        Ok(reader) => {
            let spec = reader.spec();
            if spec.sample_rate != 16_000
                || spec.channels != 1
                || spec.bits_per_sample != 16
                || spec.sample_format != hound::SampleFormat::Int
            {
                eprintln!(
                    "error: expected 16 kHz mono 16-bit PCM WAV, got {} Hz / {} ch / {}-bit {:?}",
                    spec.sample_rate, spec.channels, spec.bits_per_sample, spec.sample_format
                );
                return 2;
            }
        }
        Err(e) => {
            eprintln!("error: cannot open {}: {}", wav.display(), e);
            return 2;
        }
    }

    let samples = match crate::audio_toolkit::read_wav_samples(&wav) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error: failed to read {}: {}", wav.display(), e);
            return 2;
        }
    };
    let audio_secs = samples.len() as f64 / 16_000.0;

    let tm = app.state::<Arc<TranscriptionManager>>();

    let model_id = args
        .model
        .clone()
        .unwrap_or_else(|| settings::get_settings(app).selected_model);
    if model_id.is_empty() {
        eprintln!("error: no model selected (pass --model or pick one in the app)");
        return 2;
    }

    // --device-index hard-selects the compute device for this load by its
    // --list-devices index (whisper.cpp models only; not persisted). Omit it to
    // use the persisted accelerator setting.
    let device_index = args.device_index;
    let requested_device = match device_index {
        Some(idx) => format!("index {}", idx),
        None => "settings".to_string(),
    };

    // Cold load (timed).
    let load_start = Instant::now();
    if let Err(e) = tm.load_model_with_device(&model_id, device_index) {
        eprintln!("error: load_model('{}') failed: {}", model_id, e);
        return 1;
    }
    let load_ms = load_start.elapsed().as_millis() as u64;
    let bound_backend = tm.current_backend();

    let runs = args.repeat.unwrap_or(1).max(1);
    let mut times_ms: Vec<u64> = Vec::new();
    let mut text = String::new();
    for i in 0..runs {
        // If the model's unload-timeout is "Immediately", transcribe() unloads
        // the engine after each run; reload (untimed) so repeats keep working
        // and the inference timing below stays clean.
        if !tm.is_model_loaded() {
            if let Err(e) = tm.load_model_with_device(&model_id, device_index) {
                eprintln!("error: reload before run {} failed: {}", i + 1, e);
                return 1;
            }
        }
        let t = Instant::now();
        match tm.transcribe(samples.clone()) {
            Ok(out) => text = out,
            Err(e) => {
                eprintln!("error: transcribe failed: {}", e);
                return 1;
            }
        }
        times_ms.push(t.elapsed().as_millis() as u64);
    }
    let best_ms = times_ms.iter().copied().min().unwrap_or(0);
    let rtf = if best_ms > 0 {
        audio_secs / (best_ms as f64 / 1000.0)
    } else {
        0.0
    };

    if args.json {
        println!(
            "{}",
            serde_json::json!({
                "model": model_id,
                "requested_device": requested_device,
                "bound_backend": bound_backend,
                "audio_secs": audio_secs,
                "load_ms": load_ms,
                "transcribe_ms": times_ms,
                "best_ms": best_ms,
                "rtf": rtf,
                "text": text,
            })
        );
    } else {
        println!(
            "model={} device={} backend={} audio={:.2}s load={}ms best={}ms rtf={:.2}x",
            model_id,
            requested_device,
            bound_backend.as_deref().unwrap_or("unknown"),
            audio_secs,
            load_ms,
            best_ms,
            rtf,
        );
        println!("text: {}", text);
    }
    0
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run(cli_args: CliArgs) {
    // Avoid ggml-metal residency-set teardown assertions when a native engine
    // outlives the Tauri shutdown sequence (#1902). This must happen before
    // transcribe-cpp initializes its Metal device. Advanced users can restore
    // upstream residency behavior with HANDY_METAL_RESIDENCY=1.
    #[cfg(target_os = "macos")]
    if std::env::var("HANDY_METAL_RESIDENCY").as_deref() == Ok("1") {
        // ggml treats GGML_METAL_NO_RESIDENCY as presence-based, so remove an
        // inherited value as well when explicitly opting back in.
        std::env::remove_var("GGML_METAL_NO_RESIDENCY");
    } else {
        std::env::set_var("GGML_METAL_NO_RESIDENCY", "1");
    }

    // [GRAIN] Cap the talk-back TTS thread pool. `xn` sets this through an env
    // var, so it must happen here, before any other thread exists.
    grain_tts::init_threads();

    // Pin glibc's dynamic mmap threshold before the first large allocation,
    // so per-dictation transient buffers are returned to the OS on free
    // instead of accumulating in malloc arenas (#1792). No-op off Linux/glibc.
    memory::init_allocator();

    // Detect portable mode before anything else
    portable::init();

    // Parse console logging directives from RUST_LOG, falling back to info-level logging
    // when the variable is unset
    let console_filter = build_console_filter();

    let specta_builder = command_bindings();

    #[cfg(all(debug_assertions, not(feature = "agent-harness")))]
    specta_builder
        .export(
            Typescript::default().bigint(BigIntExportBehavior::Number),
            "../src/app/bindings.ts",
        )
        .expect("Failed to export typescript bindings");

    let invoke_handler = specta_builder.invoke_handler();
    #[cfg(feature = "agent-harness")]
    let invoke_handler = {
        let harness_handler: fn(tauri::ipc::Invoke) -> bool = tauri::generate_handler![
            grain_agent_harness::agent_harness_status,
            grain_agent_harness::agent_harness_set_mcp_development,
            grain_agent_harness::agent_harness_submit,
            grain_agent_harness::agent_harness_shutdown,
            grain_agent_harness_mcp::agent_harness_mcp,
            grain_agent_harness_mcp::agent_harness_configured_consent,
        ];
        move |invoke: tauri::ipc::Invoke| {
            if invoke.message.command().starts_with("agent_harness_") {
                harness_handler(invoke)
            } else {
                invoke_handler(invoke)
            }
        }
    };

    // The headless path must run as its own instance (see the single-instance
    // note below), not forward to an already-running app.
    #[cfg(all(debug_assertions, not(feature = "agent-harness")))]
    let agent_probe = std::env::var_os("GRAIN_AGENT_PROBE_FILE").map(std::path::PathBuf::from);
    #[cfg(not(all(debug_assertions, not(feature = "agent-harness"))))]
    let agent_probe: Option<std::path::PathBuf> = None;
    let headless_mode = cli_args.transcribe_file.is_some()
        || cli_args.list_devices
        || cli_args.list_models
        || agent_probe.is_some();

    #[allow(unused_mut)]
    let mut builder = tauri::Builder::default()
        .device_event_filter(tauri::DeviceEventFilter::Always)
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            LogBuilder::new()
                .level(log::LevelFilter::Trace) // Set to most verbose level globally
                .max_file_size(500_000)
                .rotation_strategy(RotationStrategy::KeepOne)
                .clear_targets()
                .targets([
                    // Console output respects RUST_LOG environment variable. In
                    // headless mode (--transcribe-file/--list-devices) stdout
                    // carries only the result (JSON or plain), so send console
                    // logs to stderr instead to keep stdout clean for parsing.
                    Target::new(if headless_mode {
                        TargetKind::Stderr
                    } else {
                        TargetKind::Stdout
                    })
                    .filter({
                        let console_filter = console_filter.clone();
                        move |metadata| console_filter.enabled(metadata)
                    }),
                    // File logs respect the user's settings (stored in FILE_LOG_LEVEL atomic)
                    Target::new(if let Some(data_dir) = portable::data_dir() {
                        TargetKind::Folder {
                            path: data_dir.join("logs"),
                            file_name: Some("handy".into()),
                        }
                    } else {
                        TargetKind::LogDir {
                            file_name: Some("handy".into()),
                        }
                    })
                    .filter(|metadata| {
                        let file_level = FILE_LOG_LEVEL.load(Ordering::Relaxed);
                        metadata.level() <= level_filter_from_u8(file_level)
                    }),
                    // Stream logs to the webview (via the `log://log` event) so the
                    // shared Debug/extension live viewer can show them in real time.
                    // It shares the file log level so that setting still controls
                    // verbosity.
                    Target::new(TargetKind::Webview).filter(|metadata| {
                        WEBVIEW_LOG_STREAMING.load(Ordering::Relaxed)
                            && metadata.level()
                                <= level_filter_from_u8(FILE_LOG_LEVEL.load(Ordering::Relaxed))
                    }),
                ])
                .build(),
        );

    #[cfg(target_os = "macos")]
    {
        builder = builder.plugin(tauri_nspanel::init());
    }

    // Single-instance forwards CLI args to an already-running Handy and exits.
    // That would make the headless path (--transcribe-file/--list-devices) a
    // silent no-op whenever the app is already open, so skip it in headless mode
    // and run a standalone instance instead.
    if !headless_mode && !cfg!(feature = "agent-harness") {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
            if args.iter().any(|a| a == "--toggle-transcription") {
                signal_handle::send_transcription_input(app, "transcribe", "CLI");
            } else if args.iter().any(|a| a == "--toggle-post-process") {
                signal_handle::send_transcription_input(app, "transcribe_with_post_process", "CLI");
            } else if args.iter().any(|a| a == "--cancel") {
                crate::utils::cancel_current_operation(app);
            } else {
                // A second process was launched without remote-control flags
                // (e.g. the binary run from a shell). On macOS, relaunching the
                // bundle from Spotlight/Finder/Dock does not start a process —
                // it arrives as RunEvent::Reopen below — but treat this the
                // same way: raise the window and recreate a possibly vanished
                // tray icon (#1948).
                #[cfg(target_os = "macos")]
                tray::recreate_tray_icon(app);
                show_main_window(app);
            }
        }));
    }

    #[allow(unused_mut)]
    let mut app = builder
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_macos_permissions::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec![]),
        ))
        .manage(cli_args.clone())
        .manage(notices::NoticeStore::default())
        .manage(grain_update::UpdateState::default())
        .setup(move |app| {
            specta_builder.mount_events(app);

            // Headless one-shot path (`--transcribe-file` / `--list-devices`):
            // initialize only what transcription needs — store/paths (via the
            // registered plugins), the model + transcription managers, and the
            // accelerator settings — then run on a worker thread and exit. This
            // deliberately skips the window, tray, overlay, audio recorder (so it
            // never opens the mic, even with always_on_microphone set), signal
            // handlers, and autostart that the normal UI path
            // (initialize_core_logic) sets up.
            if headless_mode {
                let app_handle = app.handle().clone();
                #[cfg(all(debug_assertions, not(feature = "agent-harness")))]
                if agent_probe.is_some() {
                    grain_agent_probe::check_identity(&app_handle)
                        .map_err(std::io::Error::other)?;
                }
                // [GRAIN] AppContext must be staged before the managers — the
                // ModelManager reads settings during construction.
                {
                    let resource_dir = app
                        .path()
                        .resource_dir()
                        .unwrap_or_else(|_| std::path::PathBuf::from("."));
                    let data_dir = crate::portable::app_data_dir(&app_handle)
                        .unwrap_or_else(|_| std::path::PathBuf::from("."));
                    app.manage(grain_core::AppContext::new(resource_dir, data_dir));
                }
                // The extension probe needs no ASR managers or inference engine.
                #[cfg(all(debug_assertions, not(feature = "agent-harness")))]
                if let Some(path) = agent_probe.clone() {
                    grain_agent_probe::launch(app_handle, path);
                    return Ok(());
                }
                let model_manager = Arc::new(
                    ModelManager::new(&app_handle).expect("Failed to initialize model manager"),
                );
                let transcription_manager = Arc::new(
                    TranscriptionManager::new(&app_handle, model_manager.clone())
                        .expect("Failed to initialize transcription manager"),
                );
                managers::transcription::report_compute_devices(&transcription_manager);
                app_handle.manage(model_manager);
                app_handle.manage(transcription_manager);

                let handle = app_handle.clone();
                let args = cli_args.clone();
                std::thread::spawn(move || {
                    let code = run_headless_guarded(|| run_headless_transcription(&handle, &args));
                    // Drop the loaded engine before teardown: ggml-metal's global
                    // device free asserts (SIGABRT) if a model's Metal resources
                    // are still alive at C++ static-destructor time.
                    if let Some(tm) = handle.try_state::<Arc<TranscriptionManager>>() {
                        let _ = tm.unload_model();
                    }
                    // process::exit (not app.exit, which exits 0 regardless) so the
                    // exit code propagates to the shell. Flush first since
                    // process::exit runs no destructors / buffer flushes.
                    use std::io::Write;
                    let _ = std::io::stdout().flush();
                    let _ = std::io::stderr().flush();
                    std::process::exit(code);
                });
                return Ok(());
            }

            // Create main window programmatically so we can set data_directory
            // for portable mode (redirects WebView2 cache to portable Data dir).
            // [GRAIN] Built eagerly (hidden) by `build_main_window` further down,
            // once every managed state its commands need exists. Upstream's
            // #1778 `.maximizable(true)` is already applied there.

            // [GRAIN] Build the headless core context and own it as managed state
            // BEFORE any get_settings() call routes through it. AppContext loads +
            // migrates the owned settings JSON (secrets in a separate file).
            {
                let resource_dir = app
                    .path()
                    .resource_dir()
                    .unwrap_or_else(|_| std::path::PathBuf::from("."));
                let data_dir = crate::portable::app_data_dir(&app.handle())
                    .unwrap_or_else(|_| std::path::PathBuf::from("."));
                app.manage(grain_core::AppContext::new(resource_dir, data_dir));
            }

            #[cfg(feature = "agent-harness")]
            grain_agent_harness::configure(app.handle()).map_err(std::io::Error::other)?;
            let mut settings = get_settings(&app.handle());

            // CLI --debug flag overrides debug_mode and log level (runtime-only, not persisted)
            if cli_args.debug {
                settings.debug_mode = true;
                settings.log_level = settings::LogLevel::Trace;
            }

            let tauri_log_level: tauri_plugin_log::LogLevel =
                settings::to_tauri_log_level(settings.log_level); // [GRAIN]
            let file_log_level: log::Level = tauri_log_level.into();
            // Store the file log level in the atomic for the filter to use
            FILE_LOG_LEVEL.store(file_log_level.to_level_filter() as u8, Ordering::Relaxed);
            // Only forward logs to the webview while one of the two live-log
            // consumers is enabled. This also honors the runtime `--debug`
            // override applied to `settings` above.
            // Without this the flag stays at its `false` default until debug mode
            // is toggled, so a user who already had it enabled opens the viewer to
            // an empty panel.
            // Build the runtime first: its Trace logs would re-enter spawn() mid-init and deadlock.
            let _ = tauri::async_runtime::handle();
            WEBVIEW_LOG_STREAMING.store(
                settings.debug_mode
                    || (cfg!(feature = "agent-harness") && settings.extension_developer_mode),
                Ordering::Relaxed,
            );
            let app_handle = app.handle().clone();
            app.manage(TranscriptionCoordinator::new(app_handle.clone()));

            initialize_core_logic(&app_handle);

            // [GRAIN] Accelerator enumeration is NOT pre-warmed at boot:
            // `get_available_accelerators` enumerates transcribe-cpp's GPU
            // devices lazily through the supervisor the first time the
            // Advanced page asks for it — that page already shows a loading
            // state, so the one-time cost is paid only when actually needed
            // ("if it's not in use, destroy it").

            // [GRAIN] Secure Input monitor (macOS): detects stuck secure input
            // that silently blocks keyed shortcuts. Upstream also pre-warms
            // accelerators and an overlay cache here; Grain does neither -- see
            // the note above, and grain_overlay owns the overlay path.
            secure_input::init(&app_handle);

            // [GRAIN] Update discovery is backend-owned so it does not depend
            // on the WebView having mounted. This is one delayed task, not a
            // resident polling engine.
            #[cfg(not(feature = "agent-harness"))]
            grain_update::spawn_automatic_check(app_handle.clone());

            // Hide tray icon if --no-tray was passed
            if cli_args.no_tray {
                tray::set_tray_visibility(&app_handle, false);
            }

            // [GRAIN] No eager main window: a hidden launch keeps the WebView
            // out of memory entirely; `show_main_window` builds it on demand.

            // Show main window only if not starting hidden.
            // CLI --start-hidden flag overrides the setting.
            // But if permission onboarding is required, always show the window.
            let should_hide = settings.start_hidden || cli_args.start_hidden;
            let should_force_show = should_force_show_permissions_window(&app_handle)
                || grain_onboarding::force_onboarding_for_development();
            let should_show_after_update = grain_update::take_show_after_update(&app_handle);

            // If start_hidden but tray is disabled, we must show the window
            // anyway. Without a tray icon, the dock is the only way back in.
            let tray_available = settings.show_tray_icon && !cli_args.no_tray;
            let show = should_show_main_window_on_launch(
                should_show_after_update,
                should_force_show,
                should_hide,
                tray_available,
            );
            if show {
                show_main_window(&app_handle);
            }
            // [GRAIN] The backend owns starting the runtime (shortcuts, enigo):
            // on a hidden launch, and on any launch once setup is finished.
            // Leaving it to the UI left the Agent and every shortcut dead until
            // the main window had loaded (seconds in dev), or forever when it
            // was closed first. During onboarding the UI starts them itself.
            // Both commands are idempotent, so the UI's later call is a no-op.
            if !show || (!should_force_show && grain_onboarding::setup_finished(&app_handle)) {
                let _ = commands::initialize_shortcuts(app_handle.clone());
                let _ = commands::initialize_enigo(app_handle.clone());
            }

            // Grain wasn't running, so no single-instance callback handles this
            // flag; do it here (Handy #2557). Must stay at the end of setup():
            // recording starts immediately and needs the managers, tray and
            // overlay. `--cancel` stays a no-op on a cold start.
            if cli_args.toggle_transcription {
                signal_handle::send_transcription_input(&app_handle, "transcribe", "CLI");
            } else if cli_args.toggle_post_process {
                signal_handle::send_transcription_input(
                    &app_handle,
                    "transcribe_with_post_process",
                    "CLI",
                );
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            // [GRAIN] No `api`: the main window is destroyed, never kept hidden.
            tauri::WindowEvent::CloseRequested { .. } => {
                // [GRAIN] The Agent notch owns its transient shortcuts while
                // recording, working or showing a reply.
                if window.label() == agent::PANEL_LABEL {
                    agent::unregister_transient_shortcuts_deferred(&window.app_handle());
                    return;
                }

                // [GRAIN] Unlike upstream, closing the MAIN window destroys it
                // instead of hiding it, so the settings WebView (and, once no
                // other window uses one, the whole WebView2 runtime) leaves
                // memory. Reopening rebuilds it. The tray keeps the process
                // alive (ExitRequested in `run`); --no-tray closes to quit.
                #[cfg(target_os = "macos")]
                if window.label() == "main" {
                    let settings = get_settings(&window.app_handle());
                    let tray_visible =
                        settings.show_tray_icon && !window.app_handle().state::<CliArgs>().no_tray;
                    if tray_visible {
                        // Tray is available: hide the dock icon, app lives in the tray
                        let res = window
                            .app_handle()
                            .set_activation_policy(tauri::ActivationPolicy::Accessory);
                        if let Err(e) = res {
                            log::error!("Failed to set activation policy: {}", e);
                        }
                    }
                    // No tray: keep the dock icon visible so the user can reopen
                }
            }
            tauri::WindowEvent::ThemeChanged(theme) => {
                log::info!("Theme changed to: {:?}", theme);
                // Re-apply the current tray state with the new theme's icon set
                utils::refresh_tray_icon(window.app_handle());
                // [GRAIN] The tray is not the only surface that follows the OS.
                // Re-resolve and tell the pill, capsule, and every host webview
                // at once — a no-op in effect unless the user
                // is on `ThemeMode::System`.
                grain_theme::refresh_from_os(&window.app_handle());
            }
            // [GRAIN] There is deliberately no `Resized` handler. The main window
            // used to be locked to a 1280:760 aspect ratio here, because its whole
            // contents were ONE `transform: scale()` on a fixed design canvas — so
            // any other shape would have letterboxed. Grain Note now lives in this
            // window, people maximise it to write, and scaling an editor up just
            // renders the same few lines at twice the size on a monitor that could
            // have shown twice as many. The window is an ordinary fluid window.
            _ => {}
        })
        .invoke_handler(invoke_handler)
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    // [GRAIN] Core settings are created during setup/Ready, so start GUI
    // launches as Accessory. The existing show-window decision promotes to
    // Regular for visible/no-tray/onboarding/update launches. Accessory ->
    // Regular is supported; a post-launch Regular -> Accessory demotion is not
    // reliable on recent macOS. Headless CLI runs keep their original policy.
    #[cfg(target_os = "macos")]
    if !headless_mode {
        app.set_activation_policy(tauri::ActivationPolicy::Accessory);
    }

    app.run(move |app, event| {
        #[cfg(target_os = "macos")]
        if let tauri::RunEvent::Reopen { .. } = &event {
            // Fired when the already-running bundle is launched again from
            // Spotlight/Finder or the Dock icon is clicked. If the settings
            // window is hidden, the user is likely looking for a tray icon
            // that vanished (#1948): recreate it. When the window is
            // already visible this is just a focus request and the tray is
            // left alone.
            let window_visible = app
                .get_webview_window("main")
                .and_then(|w| w.is_visible().ok())
                .unwrap_or(false);
            if !window_visible {
                tray::recreate_tray_icon(app);
            }
            show_main_window(app);
        }
        // [GRAIN] Closing the settings window destroys it. Keep the
        // process alive in the tray so dictation/rolling/pill keep working —
        // unless launched with --no-tray, where closing is meant to quit. The
        // tray "Quit" uses app.exit(0) alongside setting INTENTIONAL_QUIT, which bypasses this prevention.
        if let tauri::RunEvent::ExitRequested { api, code, .. } = &event {
            // An updater restart must pass through even though ordinary
            // window closure keeps the process alive in the tray.
            if should_prevent_tray_exit(
                *code,
                app.state::<CliArgs>().no_tray,
                INTENTIONAL_QUIT.load(Ordering::Relaxed),
            ) {
                api.prevent_exit();
            }
        }
        if matches!(event, tauri::RunEvent::Exit) {
            grain_slint_overlay::shutdown();
        }
    });
}

// Keep non-visual binding generation on the same registry the application uses.
fn command_bindings() -> Builder<tauri::Wry> {
    Builder::<tauri::Wry>::new()
        .commands(collect_commands![
            grain_update::check_for_update,
            grain_update::get_cached_update,
            grain_update::install_update,
            shortcut::change_binding,
            shortcut::reset_binding,
            grain_shortcuts::change_shortcut_activation_setting,
            shortcut::change_audio_feedback_setting,
            shortcut::change_audio_feedback_volume_setting,
            shortcut::change_sound_theme_setting,
            grain_commands::change_default_panel_setting,
            grain_commands::context_profiles,
            grain_commands::set_context_profile_instruction,
            grain_commands::site_icon,
            grain_commands::installed_apps,
            grain_commands::app_icon,
            grain_commands::context_custom_profiles,
            grain_commands::update_context_custom_profiles,
            shortcut::change_start_hidden_setting,
            shortcut::change_autostart_setting,
            shortcut::change_translate_to_english_setting,
            shortcut::change_selected_language_setting,
            grain_transcription::change_chinese_script_setting,
            grain_transcription::change_long_form_chunking_setting,
            grain_transcription::change_vad_enabled_setting,
            grain_transcription::change_vad_backend_setting,
            shortcut::change_overlay_position_setting,
            grain_overlay::change_overlay_style_setting,
            grain_overlay::change_pill_hide_close_button_setting,
            grain_overlay::overlay_snapshot,
            grain_overlay::overlay_cancel,
            grain_commands::change_pill_show_app_icon_setting,
            shortcut::change_debug_mode_setting,
            shortcut::change_word_correction_threshold_setting,
            shortcut::change_extra_recording_buffer_setting,
            shortcut::change_language_detection_setting,
            shortcut::change_language_detection_window_setting,
            shortcut::change_paste_delay_ms_setting,
            shortcut::change_paste_delay_after_ms_setting,
            shortcut::change_reliable_paste_setting,
            shortcut::change_paste_method_setting,
            shortcut::get_available_typing_tools,
            shortcut::change_typing_tool_setting,
            shortcut::change_external_script_path_setting,
            shortcut::change_clipboard_handling_setting,
            shortcut::change_auto_submit_setting,
            shortcut::change_auto_submit_key_setting,
            grain_locale::resolve_app_locale,
            grain_onboarding::resolve_onboarding_state,
            grain_onboarding::onboarding_step_after_permissions,
            grain_theme::get_theme,
            grain_theme::set_theme_mode,
            shortcut::change_experimental_enabled_setting,
            shortcut::change_post_process_base_url_setting,
            shortcut::change_post_process_api_key_setting,
            shortcut::change_post_process_model_setting,
            shortcut::set_post_process_provider,
            shortcut::fetch_post_process_models,
            shortcut::add_post_process_prompt,
            shortcut::update_post_process_prompt,
            shortcut::delete_post_process_prompt,
            shortcut::set_post_process_selected_prompt,
            shortcut::update_custom_words,
            grain_commands::update_snippets,
            grain_commands::change_spoken_languages_setting,
            grain_commands::change_capture_end_with_ai_setting,
            grain_commands::change_capture_always_ai_setting,
            grain_commands::change_context_awareness_enabled_setting,
            grain_commands::change_agent_enabled_setting,
            grain_commands::change_agent_notch_autohide_setting,
            grain_commands::change_snippets_enabled_setting,
            grain_commands::change_agent_screen_image_setting,
            grain_commands::change_agent_talk_back_setting, // [GRAIN]
            grain_commands::change_agent_compact_voice_setting, // [GRAIN]
            grain_commands::agent_voice_presets, // [GRAIN]
            grain_commands::change_agent_voice_setting, // [GRAIN]
            grain_commands::agent_voice_outputs, // [GRAIN]
            grain_commands::change_agent_voice_output_setting, // [GRAIN]
            grain_commands::change_agent_dynamic_ui_setting, // [GRAIN]
            grain_commands::change_agent_polished_ui_setting, // [GRAIN]
            grain_commands::agent_chat_size, // [GRAIN] resizable chat
            grain_commands::set_agent_chat_size, // [GRAIN]
            grain_commands::change_meet_auto_summary_setting, // [GRAIN]
            grain_commands::change_meet_auto_title_setting,   // [GRAIN]
            grain_commands::change_meet_auto_transcribe_setting, // [GRAIN]
            grain_commands::change_scrap_that_enabled_setting,
            grain_commands::change_paste_catch_enabled_setting,
            grain_dictionary::set_learn_from_edits,
            grain_overlay::resolve_dictionary_suggestion,
            paste_catch::resolve_clipboard_offer,
            grain_commands::detect_active_app,
            shortcut::suspend_binding,
            shortcut::resume_binding,
            shortcut::suspend_all_bindings,
            shortcut::resume_all_bindings,
            shortcut::change_mute_while_recording_setting,
            shortcut::change_append_trailing_space_setting,
            grain_mcp::mcp_provider_status,
            grain_mcp::mcp_set_client_credentials,
            grain_mcp::mcp_set_provider_enabled,
            grain_mcp::mcp_connect_provider,
            grain_mcp::mcp_cancel_sign_in,
            grain_mcp::mcp_disconnect_provider,
            grain_mcp::mcp_test_provider,
            grain_mcp::composio::composio_status,
            grain_mcp::composio::composio_set_api_key,
            grain_mcp::composio::composio_remove_api_key,
            grain_mcp::composio::composio_catalog,
            grain_mcp::composio::composio_connect,
            grain_mcp::composio::composio_cancel_connect,
            grain_mcp::composio::composio_disconnect,
            grain_mcp::composio::composio_set_enabled,
            grain_mcp::connections::mcp_connections_list,
            grain_mcp::connections::mcp_connection_import,
            grain_mcp::connections::mcp_connection_replace,
            grain_mcp::connections::mcp_connection_remove,
            grain_mcp::connections::mcp_connection_set_enabled,
            grain_mcp::connections::mcp_connection_connect,
            grain_mcp::connections::mcp_connection_status,
            grain_mcp::connections::mcp_connection_disconnect,
            grain_mcp::connections::mcp_connection_set_client_credentials,
            grain_mcp::connections::mcp_connection_clear_client_credentials,
            shortcut::change_lazy_stream_close_setting,
            // [GRAIN] change_vad_enabled_setting intentionally not registered;
            // upstream #1738 filler-word toggle is.
            shortcut::change_filler_word_removal_enabled_setting,
            shortcut::change_app_language_setting,
            shortcut::change_update_checks_setting,
            shortcut::change_keyboard_implementation_setting,
            shortcut::get_keyboard_implementation,
            shortcut::change_show_tray_icon_setting,
            shortcut::change_transcribe_accelerator_setting,
            shortcut::change_transcribe_gpu_device,
            shortcut::get_available_accelerators,
            shortcut::handy_keys::start_handy_keys_recording,
            shortcut::handy_keys::stop_handy_keys_recording,
            secure_input::get_secure_input_status,
            secure_input::run_keyboard_diagnostic,
            show_main_window_command,
            agent::agent_get_context,
            agent::agent_take_instruction,
            agent::agent_present_reply,
            agent::agent_stop_speech, // [GRAIN] talk-back stop
            agent::agent_open_summon,
            agent::agent_panel_voice_start, // [GRAIN] dictate into the open chat
            agent::agent_panel_voice_stop,
            agent::agent_input_submit,
            agent::agent_collapse_to_listening,
            agent::agent_reopen_listening,
            agent::agent_copy,
            agent::agent_run,
            agent::agent_confirm_action,
            agent::agent_notch_status,
            agent::agent_cancel_notch,
            agent::agent_dismiss_notch,
            agent::agent_stop, // [GRAIN] Stop button in the expanded notch
            agent::agent_notch_shape,
            grain_agent_history::agent_history,
            grain_agent_history::agent_history_append,
            grain_agent_history::agent_history_new,
            grain_agent_history::agent_history_list,
            grain_agent_history::agent_history_open,
            grain_agent_history::agent_history_delete,
            grain_agent_history::agent_notch_set_mode,
            grain_agent_link::agent_open_link,
            commands::cancel_operation,
            commands::is_portable,
            commands::get_app_dir_path,
            commands::get_app_settings,
            grain_provider_commands::pp_get_pool,
            grain_provider_commands::pp_set_fallback_enabled,
            grain_provider_commands::pp_upsert_provider,
            grain_provider_commands::pp_remove_provider,
            grain_provider_commands::pp_reorder_providers,
            commands::get_default_settings,
            commands::get_log_dir_path,
            commands::set_log_level,
            commands::open_recordings_folder,
            commands::open_log_dir,
            commands::open_app_data_dir,
            commands::check_apple_intelligence_available,
            commands::initialize_enigo,
            commands::initialize_shortcuts,
            commands::complete_onboarding,
            commands::models::get_available_models,
            commands::models::get_model_info,
            commands::models::download_model,
            commands::models::download_language_detector,
            commands::models::is_language_detector_downloaded,
            commands::models::delete_model,
            commands::models::cancel_download,
            commands::models::set_active_model,
            commands::models::get_current_model,
            commands::models::get_transcription_model_status,
            commands::models::is_model_loading,
            commands::models::has_any_models_available,
            commands::models::has_any_models_or_downloads,
            commands::models::rescan_local_models,
            commands::audio::update_microphone_mode,
            commands::audio::get_microphone_mode,
            commands::audio::get_windows_microphone_permission_status,
            commands::audio::open_microphone_privacy_settings,
            commands::audio::get_available_microphones,
            commands::audio::set_selected_microphone,
            commands::audio::get_selected_microphone,
            commands::audio::get_available_output_devices,
            commands::audio::set_selected_output_device,
            commands::audio::get_selected_output_device,
            commands::audio::play_test_sound,
            commands::audio::check_custom_sounds,
            commands::audio::set_clamshell_microphone,
            commands::audio::get_clamshell_microphone,
            commands::audio::is_recording,
            commands::audio::get_microphone_channels,
            commands::audio::set_selected_channel,
            commands::audio::change_airpods_mode_setting,
            commands::transcription::set_model_unload_timeout,
            commands::transcription::get_model_load_status,
            commands::transcription::get_language_status,
            commands::transcription::unload_model_manually,
            commands::history::get_history_entries,
            commands::history::toggle_history_entry_saved,
            commands::history::get_audio_file_path,
            commands::history::delete_history_entry,
            commands::history::retry_history_entry_transcription,
            commands::history::cancel_history_entry_transcription,
            commands::history::transcribe_file,
            grain_file_transcription::get_transcription_jobs,
            commands::history::update_history_limit,
            commands::history::update_recording_retention_period,
            helpers::clamshell::is_laptop,
            // [GRAIN] Grain Meet.
            grain_meet::commands::meet_status,
            grain_meet::commands::meet_list,
            grain_meet::commands::meet_sources,
            grain_meet::commands::meet_set_sources,
            grain_meet::commands::meet_set_source_muted,
            grain_meet::commands::meet_set_paused,
            grain_meet::commands::meet_start_recording,
            grain_meet::commands::meet_stop_recording,
            grain_meet::commands::meet_process,
            grain_meet::commands::meet_cancel_processing,
            grain_meet::commands::meet_transcript,
            grain_meet::commands::meet_rename,
            grain_meet::commands::meet_delete,
            grain_meet::commands::meet_playback_audio,
            grain_model_files::grain_model_status,   // [GRAIN] Grain's own models
            grain_model_files::grain_model_download, // [GRAIN]
            grain_model_files::grain_model_cancel,   // [GRAIN]
            grain_model_files::grain_model_delete,   // [GRAIN]
            grain_meet::ai::meet_ai_available,    // [GRAIN]
            grain_meet::ai::meet_summary,         // [GRAIN]
            grain_meet::ai::meet_generate_summary, // [GRAIN]
            grain_recall_mcp::recall_mcp_status,      // [GRAIN]
            grain_recall_mcp::recall_mcp_set_enabled, // [GRAIN]
            grain_recall_mcp::recall_mcp_connect,     // [GRAIN]
            grain_recall_mcp::recall_mcp_disconnect,  // [GRAIN]
            grain_app_route::take_main_window_route,  // [GRAIN]
        ])
        .events(collect_events![
            grain_app_route::MainWindowRoute,
            grain_update::UpdateAvailable,
            grain_update::UpdateDownloadProgress,
            managers::history::HistoryUpdatePayload,
            managers::transcription_jobs::TranscriptionJob,
            // Typed live-caption events used by the recording WebView.
            managers::transcription::StreamPhaseEvent,
            managers::transcription::StreamTextEvent,
            actions::TranscriptionCompleteEvent,
            notices::NoticesChanged,
            // [GRAIN] The webview event surface, typed. Registration alone is
            // what puts these in bindings.ts; the emit sites are untouched (and
            // most are inside handy/, which must stay byte-identical). See
            // grain_events for why this bus and DaemonEvent are both correct.
            grain_events::ShowOverlay,
            grain_events::HideOverlay,
            grain_events::RecordingReady,
            grain_events::MicLevel,
            grain_events::GrainOverlayContext,
            grain_events::GrainOverlayPosition,
            grain_events::GrainOverlayCompactCloseHidden,
            grain_events::ModelStateChanged,
            grain_events::ModelDownloadProgress,
            grain_events::ModelDownloadComplete,
            grain_events::ModelDownloadCancelled,
            grain_events::ModelDeleted,
            grain_events::ModelVerificationStarted,
            grain_events::ModelVerificationCompleted,
            grain_events::ModelExtractionStarted,
            grain_events::ModelExtractionCompleted,
            grain_events::RecordingError,
            grain_events::PasteError,
            grain_theme::ThemeChanged,
            grain_meet::commands::MeetStatusChanged, // [GRAIN]
            grain_model_files::GrainModelProgress, // [GRAIN]
        ])
}

#[cfg(test)]
mod binding_export {
    #[test]
    #[ignore = "writes the generated frontend bindings; run explicitly after command changes"]
    fn export_bindings() {
        super::command_bindings()
            .export(
                super::Typescript::default().bigint(super::BigIntExportBehavior::Number),
                concat!(env!("CARGO_MANIFEST_DIR"), "/../src/app/bindings.ts"),
            )
            .expect("Failed to export typescript bindings");
    }
}
