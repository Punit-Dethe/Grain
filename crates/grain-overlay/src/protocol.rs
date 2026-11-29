//! Newline-delimited JSON IPC protocol between Grain's Tauri host and the
//! resident `grain-overlay` Slint worker.

use serde::{Deserialize, Serialize};

/// Overlay placement relative to the screen edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum OverlayEdge {
    Top,
    #[default]
    Bottom,
}

/// Target window bounds calculated by the host (which already knows the active
/// monitor, DPI scale, accessibility text scale, and work area).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct WindowPlacement {
    /// Physical pixels on Windows; logical points on macOS/Linux.
    pub physical: bool,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// Display DPI scale factor of the destination monitor (e.g. 1.0, 1.25, 1.5, 2.0).
    #[serde(default = "default_one")]
    pub dpi_scale: f32,
    /// Content scale multiplier (e.g. Windows accessibility text scale, 1.0 by default).
    #[serde(default = "default_one")]
    pub text_scale: f32,
}

fn default_one() -> f32 {
    1.0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictionaryOfferPayload {
    pub id: u32,
    pub original: String,
    pub corrected: String,
    /// Remaining duration in milliseconds (None indicates save failed -> show error).
    pub remaining_ms: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClipboardOfferPayload {
    pub id: u32,
    /// Remaining duration in milliseconds.
    pub remaining_ms: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayStrings {
    pub transcribing: String,
    pub processing: String,
    pub loading_model: String,
    pub clipboard_title: String,
    pub clipboard_accept: String,
    pub clipboard_decline: String,
    pub clipboard_error: String,
    pub dictionary_title: String,
    pub dictionary_accept: String,
    pub dictionary_dismiss: String,
    pub dictionary_error: String,
    #[serde(default = "default_agent_starting")]
    pub agent_starting: String,
    #[serde(default = "default_agent_listening")]
    pub agent_listening: String,
    pub rtl: bool,
}

fn default_agent_starting() -> String {
    "Starting…".into()
}

fn default_agent_listening() -> String {
    "Listening…".into()
}

impl Default for OverlayStrings {
    fn default() -> Self {
        Self {
            transcribing: "Transcribing...".into(),
            processing: "Processing...".into(),
            loading_model: "Loading model…".into(),
            clipboard_title: "Copy to clipboard?".into(),
            clipboard_accept: "Copy to clipboard".into(),
            clipboard_decline: "Don’t copy".into(),
            clipboard_error: "Couldn’t copy the transcript".into(),
            dictionary_title: "Add to dictionary?".into(),
            dictionary_accept: "Add to dictionary".into(),
            dictionary_dismiss: "Don’t save".into(),
            dictionary_error: "Couldn’t save this word".into(),
            agent_starting: default_agent_starting(),
            agent_listening: default_agent_listening(),
            rtl: false,
        }
    }
}

/// Complete dictation overlay presentation state pushed from the host.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OverlayStatePayload {
    pub visible: bool,
    /// "recording", "streaming", "transcribing", "processing", "notice", "live_notice",
    /// "copy", "dictionary".
    pub state: String,
    pub ready: bool,
    pub session_id: u64,
    pub prompt_recording: bool,
    pub app_icon_enabled: bool,
    /// Optional raw premultiplied RGBA icon pixels (PILL_ICON_PX x PILL_ICON_PX x 4).
    /// Encoded as base64 only on change (`icon_changed`), or omitted to keep current icon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon_rgba_b64: Option<String>,
    /// True when `icon_rgba_b64` should replace (or clear, if None) the current icon.
    #[serde(default)]
    pub icon_update: bool,
    #[serde(default)]
    pub icon_width: u32,
    #[serde(default)]
    pub icon_height: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dictionary: Option<DictionaryOfferPayload>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clipboard_offer: Option<ClipboardOfferPayload>,
    #[serde(default)]
    pub committed: String,
    #[serde(default)]
    pub tentative: String,
    #[serde(default)]
    pub working: bool,
    #[serde(default)]
    pub work_kind: String,
}

/// Messages sent from the Grain Tauri host to the Slint overlay worker over stdin.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum HostMessage {
    Configure {
        edge: OverlayEdge,
        hide_compact_close: bool,
        #[serde(default)]
        agent_notch_autohide: bool,
        strings: OverlayStrings,
    },
    Show {
        placement: Option<WindowPlacement>,
        state: OverlayStatePayload,
    },
    Update {
        state: OverlayStatePayload,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<WindowPlacement>,
    },
    SetPlacement {
        placement: WindowPlacement,
    },
    MicLevel {
        amplitude: f32,
    },
    SetModelLoading {
        loading: bool,
    },
    OfferFailed {
        kind: OfferKind,
        id: u32,
    },
    /// Show or update the top-fused native Slint Agent listening/working/speaking notch.
    AgentNotch {
        phase: AgentNotchPhase,
        generation: u64,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        placement: Option<WindowPlacement>,
    },
    /// Hide the Agent notch (`immediate: true` when handing off to the WebView chat panel;
    /// `immediate: false` to smoothly retract back into the top resting sliver).
    AgentNotchHide {
        #[serde(default)]
        immediate: bool,
    },
    Hide,
    Shutdown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgentNotchPhase {
    Starting,
    Listening,
    Working,
    Speaking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OfferKind {
    Dictionary,
    Clipboard,
}

/// User interactions sent from the Slint overlay worker back to the host over stdout.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum OverlayAction {
    Ready,
    Cancel,
    ResolveDictionary { id: u32, save: bool },
    ResolveClipboard { id: u32, copy: bool },
    AgentCancel { generation: u64 },
    AgentPrewarm { generation: u64 },
    AgentOpen { generation: u64 },
}
