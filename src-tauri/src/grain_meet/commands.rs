//! Tauri commands and the status event for Grain Meet.
//!
//! One meeting may record and one attempt may process at a time. A meeting
//! records its own sources (see `sources`), so dictation and its microphone
//! setting are untouched while it records. Processing holds the exclusive
//! inference lease, so dictation's model is released for its duration and
//! restored afterwards.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager};
use tauri_specta::Event;

use super::analysis;
use super::processing::{self, Models, Stage};
use super::recorder::{DeviceOpener, Recording, SourceKind};
use super::sources::{self, SourceDevice, SourceSettings};
use super::storage::{self, SessionState};
use super::transcript::{self, TranscriptRevision};
use crate::grain_model_files::{ModelFiles, PinnedFile};
use crate::managers::model::ModelManager;
use crate::managers::transcription::TranscriptionManager;

/// The diarizer: Nemotron 3 Diarization Q8_0 (Streaming Sortformer v3, 8
/// speakers, OpenMDW-1.1), the model family FluidMeet and Glimpse use. Pinned
/// by revision, size and SHA-256.
const DIARIZER: PinnedFile = PinnedFile {
    name: "nemotron-3-diarization-Q8_0.gguf",
    url: "https://huggingface.co/Glimpse-Dictation/Nemotron-3-Diarization-gguf/resolve/273ebb0e65377f74576768257cd11f00c248c39d/nemotron-3-diarization-Q8_0.gguf",
    bytes: 105_936_416,
    sha256: "877ff9e77e829e30158528cfaabf56188fca11d05349e09821b3033a97d31688",
};

/// Speaker detection as one of Grain's own models (Settings shows, downloads
/// and deletes it through `grain_model_files`). In use while a meeting
/// processes.
pub(crate) const SPEAKER_MODEL: ModelFiles = ModelFiles {
    folder: &["grain-meet"],
    files: &[DIARIZER],
    in_use: processing_running,
};

fn processing_running() -> bool {
    state().processing.is_some()
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct SourceStatus {
    pub kind: SourceKind,
    /// The device being recorded.
    pub name: String,
    pub recorded_ms: u64,
    /// Peak audio level of the latest tenth of a second, 0 to 1 (0 while
    /// muted or not delivering audio).
    pub level: f32,
    /// False while this source is not delivering audio.
    pub active: bool,
    /// Muted for the rest of this recording (or until unmuted).
    pub muted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct RecordingStatus {
    pub session_id: String,
    /// Recorded time: paused time is not counted.
    pub elapsed_ms: u64,
    /// [GRAIN] Paused: every source is closed and the clock is stopped.
    pub paused: bool,
    pub sources: Vec<SourceStatus>,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct ProcessingStatus {
    pub session_id: String,
    pub stage: Stage,
}

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetStatus {
    pub recording: Option<RecordingStatus>,
    pub processing: Option<ProcessingStatus>,
    /// The last processing failure, until the next attempt starts.
    pub last_error: Option<String>,
    /// The meeting whose AI summary or title is being written, if any.
    pub summarizing: Option<String>,
}

/// Grain Meet state changed; the payload is the full current status.
#[derive(Clone, Debug, Serialize, Deserialize, Type, tauri_specta::Event)]
pub struct MeetStatusChanged(pub MeetStatus);

#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetingSummary {
    pub id: String,
    pub title: String,
    pub created_unix_ms: u64,
    pub state: SessionState,
    pub duration_ms: u64,
    pub transcript_revision: Option<u32>,
    /// The opening words of the newest transcript, for the list.
    pub preview: Option<String>,
    /// Speakers in the newest transcript (0 before transcription).
    pub speaker_count: u32,
    /// What each track recorded, in track order.
    pub sources: Vec<SourceKind>,
}

/// Recall's audio sources and what this device can offer.
#[derive(Clone, Debug, Serialize, Deserialize, Type)]
pub struct MeetSources {
    pub settings: SourceSettings,
    pub microphones: Vec<SourceDevice>,
    pub outputs: Vec<SourceDevice>,
    pub system_audio_supported: bool,
}

struct Attempt {
    session_id: String,
    attempt_id: u64,
    cancelled: Arc<AtomicBool>,
    stage: Stage,
}

#[derive(Default)]
pub(super) struct State {
    active: Option<Recording>,
    /// A start is opening its devices; a second start is refused meanwhile.
    starting: bool,
    processing: Option<Attempt>,
    last_error: Option<String>,
    /// [GRAIN] AI summary/title in flight for this meeting.
    pub(super) summarizing: Option<String>,
}

static STATE: Mutex<State> = Mutex::new(State {
    active: None,
    starting: false,
    processing: None,
    last_error: None,
    summarizing: None,
});
static NEXT_ATTEMPT: AtomicU64 = AtomicU64::new(1);

pub(super) fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

pub(super) fn meetings_root(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(crate::portable::app_data_dir(app)
        .map_err(|e| e.to_string())?
        .join("meetings"))
}

fn snapshot(state: &State) -> MeetStatus {
    MeetStatus {
        recording: state.active.as_ref().map(|recording| RecordingStatus {
            session_id: recording.session_id.clone(),
            elapsed_ms: recording.elapsed().as_millis() as u64,
            paused: recording.paused(),
            sources: recording
                .progress
                .sources
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .iter()
                .map(|source| {
                    let active = source.active.load(Ordering::Acquire);
                    let muted = source.muted.load(Ordering::Acquire);
                    SourceStatus {
                        kind: source.kind,
                        name: source.name.clone(),
                        recorded_ms: source.frames_ns.load(Ordering::Acquire) / 1_000_000,
                        // A closed (muted) or stalled device sends no frames,
                        // so its last published level would otherwise stay up.
                        level: if active && !muted {
                            f32::from_bits(source.level.load(Ordering::Acquire))
                        } else {
                            0.0
                        },
                        active,
                        muted,
                    }
                })
                .collect(),
            error: recording
                .progress
                .error
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }),
        processing: state.processing.as_ref().map(|attempt| ProcessingStatus {
            session_id: attempt.session_id.clone(),
            stage: attempt.stage,
        }),
        last_error: state.last_error.clone(),
        summarizing: state.summarizing.clone(),
    }
}

pub(super) fn emit_status(app: &AppHandle) {
    let status = snapshot(&state());
    let _ = MeetStatusChanged(status).emit(app);
}

fn summary(dir: &std::path::Path, manifest: &storage::Manifest) -> Result<MeetingSummary, String> {
    // A broken sidecar never hides a meeting from the list.
    let preview = transcript::preview(dir).ok().flatten();
    Ok(MeetingSummary {
        id: manifest.id.clone(),
        title: manifest.title.clone(),
        created_unix_ms: manifest.created_unix_ms,
        state: manifest.state,
        duration_ms: manifest.duration_ns() / 1_000_000,
        transcript_revision: transcript::latest_revision(dir)?,
        speaker_count: preview.as_ref().map_or(0, |p| p.speakers),
        preview: preview.map(|p| p.text).filter(|text| !text.is_empty()),
        sources: manifest
            .tracks
            .iter()
            .map(|track| match track.source {
                storage::TrackSource::Microphone { .. } => SourceKind::Microphone,
                _ => SourceKind::SystemAudio,
            })
            .collect(),
    })
}

#[tauri::command]
#[specta::specta]
pub fn meet_status() -> MeetStatus {
    snapshot(&state())
}

/// Recall's source settings with the devices available right now. Listing
/// devices can stall on some systems, so it runs off the async runtime.
#[tauri::command]
#[specta::specta]
pub async fn meet_sources(app: AppHandle) -> Result<MeetSources, String> {
    let root = meetings_root(&app)?;
    tauri::async_runtime::spawn_blocking(move || {
        Ok(MeetSources {
            settings: sources::load_settings(&root),
            microphones: sources::list_microphones().unwrap_or_default(),
            outputs: sources::list_outputs().unwrap_or_default(),
            system_audio_supported: sources::system_audio_supported(),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Save Recall's source settings. Dictation settings are never touched.
#[tauri::command]
#[specta::specta]
pub fn meet_set_sources(app: AppHandle, settings: SourceSettings) -> Result<(), String> {
    settings.validate()?;
    sources::save_settings(&meetings_root(&app)?, &settings)
}

/// List meetings, newest first, recovering any interrupted by a crash.
#[tauri::command]
#[specta::specta]
pub fn meet_list(app: AppHandle) -> Result<Vec<MeetingSummary>, String> {
    let root = meetings_root(&app)?;
    let active = state().active.as_ref().map(|r| r.session_id.clone());
    let mut out = Vec::new();
    for listed in storage::list_sessions(&root)? {
        let dir = storage::session_dir(&root, &listed.id)?;
        let manifest = if listed.state == SessionState::Recording
            && active.as_deref() != Some(listed.id.as_str())
        {
            match storage::recover(&dir) {
                Ok((manifest, report)) => {
                    log::info!("Recovered interrupted meeting {}: {report:?}", manifest.id);
                    manifest
                }
                Err(error) => {
                    log::warn!("Could not recover meeting {}: {error}", listed.id);
                    continue;
                }
            }
        } else {
            match storage::load_manifest(&dir) {
                Ok(manifest) => manifest,
                Err(_) => continue,
            }
        };
        out.push(summary(&dir, &manifest)?);
    }
    Ok(out)
}

/// Start recording the enabled sources into a new meeting. Returns its id.
#[tauri::command]
#[specta::specta]
pub async fn meet_start_recording(app: AppHandle, title: Option<String>) -> Result<String, String> {
    {
        let mut guard = state();
        if guard.active.is_some() || guard.starting {
            return Err("A meeting is already recording".into());
        }
        guard.starting = true;
    }
    struct Starting;
    impl Drop for Starting {
        fn drop(&mut self) {
            state().starting = false;
        }
    }
    let _starting = Starting;
    let root = meetings_root(&app)?;
    let title = title
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| "Meeting".to_string());
    // Opening devices can block for seconds (Bluetooth); not on the runtime.
    let recording = tauri::async_runtime::spawn_blocking(move || {
        let settings = sources::load_settings(&root);
        settings.validate()?;
        let mut kinds = Vec::new();
        if settings.microphone.enabled {
            kinds.push((
                SourceKind::Microphone,
                sources::microphone_name(&settings.microphone),
            ));
        }
        if settings.system_audio.enabled {
            kinds.push((
                SourceKind::SystemAudio,
                sources::output_name(settings.system_audio.device_id.as_deref()),
            ));
        }
        Recording::begin(&root, &title, &kinds, DeviceOpener(settings))
    })
    .await
    .map_err(|e| e.to_string())??;
    let id = recording.session_id.clone();
    {
        let mut guard = state();
        guard.active = Some(recording);
        guard.starting = false;
    }
    emit_status(&app);
    Ok(id)
}

/// Stop the current recording and seal its session.
#[tauri::command]
#[specta::specta]
pub async fn meet_stop_recording(app: AppHandle) -> Result<MeetingSummary, String> {
    let recording = state().active.take().ok_or("No meeting is recording")?;
    let result = tauri::async_runtime::spawn_blocking(move || recording.finish())
        .await
        .map_err(|e| e.to_string())?;
    emit_status(&app);
    let manifest = result?;
    let dir = storage::session_dir(&meetings_root(&app)?, &manifest.id)?;
    // [GRAIN] Start transcribing right away when the user asked for it. A
    // refusal (no speaker model yet, wrong model) is shown like any other
    // processing failure; the meeting itself is already safe.
    if crate::settings::get_settings(&app).meet_auto_transcribe {
        if let Err(error) = meet_process(app.clone(), manifest.id.clone()) {
            state().last_error = Some(error);
            emit_status(&app);
        }
    }
    summary(&dir, &manifest)
}

/// [GRAIN] Pause or resume the recording in progress. Pausing closes every
/// source and stops the clock; the paused time is left out of the meeting.
/// Mutes are kept. Stopping while paused saves what was recorded.
#[tauri::command]
#[specta::specta]
pub fn meet_set_paused(app: AppHandle, paused: bool) -> Result<(), String> {
    state()
        .active
        .as_mut()
        .ok_or("No meeting is recording")?
        .set_paused(paused)?;
    emit_status(&app);
    Ok(())
}

/// [GRAIN] Mute or unmute one source of the recording in progress. Muting
/// closes its device; unmuting reopens it. A source that was off when the
/// recording began is opened the first time it is turned on.
#[tauri::command]
#[specta::specta]
pub async fn meet_set_source_muted(
    app: AppHandle,
    kind: SourceKind,
    muted: bool,
) -> Result<(), String> {
    let (existing, adder) = {
        let guard = state();
        let recording = guard.active.as_ref().ok_or("No meeting is recording")?;
        (recording.source(kind), recording.adder())
    };
    if let Some(source) = existing {
        source.muted.store(muted, Ordering::Release);
        emit_status(&app);
        return Ok(());
    }
    if muted {
        return Ok(()); // never started: already silent
    }
    if kind == SourceKind::SystemAudio && !sources::system_audio_supported() {
        return Err("System audio is not available on this device".into());
    }
    let settings = sources::load_settings(&meetings_root(&app)?);
    let name = match kind {
        SourceKind::Microphone => sources::microphone_name(&settings.microphone),
        SourceKind::SystemAudio => sources::output_name(settings.system_audio.device_id.as_deref()),
    };
    // Opening a device can block for seconds (Bluetooth); not on the runtime.
    tauri::async_runtime::spawn_blocking(move || adder.add(kind, name))
        .await
        .map_err(|e| e.to_string())??;
    emit_status(&app);
    Ok(())
}

/// Prefer the multilingual Parakeet v3, then v2, then the reviewed Fluid model.
fn recall_model_priority(model_id: &str) -> Option<u8> {
    crate::tdt_flow::validate_model(model_id, false).ok()?;
    let (repository, _) = model_id.rsplit_once('/')?;
    match repository {
        "handy-computer/parakeet-tdt-0.6b-v3-gguf" => Some(0),
        "handy-computer/parakeet-tdt-0.6b-v2-gguf" => Some(1),
        crate::grain_models::FLUID_SPEECH_PRO_REPO => Some(2),
        _ => None,
    }
}

fn recall_model_path(model_manager: &ModelManager) -> Result<PathBuf, String> {
    let mut candidates: Vec<_> = model_manager
        .get_available_models()
        .into_iter()
        .filter(|model| model.is_downloaded && !model.is_downloading)
        .filter_map(|model| recall_model_priority(&model.id).map(|priority| (priority, model)))
        .collect();
    // Within each family, prefer the smallest installed artifact.
    candidates.sort_unstable_by(|(priority_a, a), (priority_b, b)| {
        (priority_a, a.size_mb, &a.id).cmp(&(priority_b, b.size_mb, &b.id))
    });
    candidates
        .into_iter()
        .find_map(|(_, model)| model_manager.get_model_path(&model.id).ok())
        .ok_or_else(|| "Download a Parakeet TDT 0.6B v3 or v2 model to transcribe meetings".into())
}

/// Start processing a recorded meeting in the background.
#[tauri::command]
#[specta::specta]
pub fn meet_process(app: AppHandle, session_id: String) -> Result<(), String> {
    let root = meetings_root(&app)?;
    let dir = storage::session_dir(&root, &session_id)?;
    if storage::load_manifest(&dir)?.state != SessionState::Recorded {
        return Err("Finish the recording before processing it".into());
    }
    let diarizer_dir = SPEAKER_MODEL.dir(&app)?;
    if !DIARIZER.present_in(&diarizer_dir) {
        return Err("Download the speaker model first".into());
    }
    let diarizer = diarizer_dir.join(DIARIZER.name);
    let asr = recall_model_path(&app.state::<Arc<ModelManager>>())?;
    let attempt_id = NEXT_ATTEMPT.fetch_add(1, Ordering::AcqRel);
    let cancelled = Arc::new(AtomicBool::new(false));
    {
        let mut guard = state();
        if guard.processing.is_some() {
            return Err("Another meeting is being processed".into());
        }
        guard.processing = Some(Attempt {
            session_id: session_id.clone(),
            attempt_id,
            cancelled: Arc::clone(&cancelled),
            stage: Stage::Preparing,
        });
        guard.last_error = None;
    }
    emit_status(&app);
    let thread_app = app.clone();
    let spawned = std::thread::Builder::new()
        .name("grain-meet-process".into())
        .spawn(move || {
            let app = thread_app;
            let models = Models { diarizer, asr };
            let manager = Arc::clone(&app.state::<Arc<TranscriptionManager>>());
            let on_stage = |stage: Stage| {
                if let Some(attempt) = state()
                    .processing
                    .as_mut()
                    .filter(|a| a.attempt_id == attempt_id)
                {
                    attempt.stage = stage;
                }
                emit_status(&app);
            };
            let result = manager.with_grain_meeting_engine(attempt_id, &cancelled, |engine| {
                processing::process(&dir, engine, &models, &attempt_id.to_string(), &on_stage)
                    .map_err(anyhow::Error::msg)
            });
            let published = result.as_ref().ok().map(|r| r.session_id.clone());
            {
                let mut guard = state();
                guard.processing = None;
                guard.last_error = match result {
                    Ok(revision) => {
                        log::info!(
                            "Meeting {} transcript revision {} published",
                            revision.session_id,
                            revision.revision
                        );
                        None
                    }
                    Err(error) if cancelled.load(Ordering::Acquire) => {
                        log::info!("Meeting processing cancelled: {error}");
                        None
                    }
                    Err(error) => Some(error.to_string()),
                };
            }
            emit_status(&app);
            if let Some(session_id) = published {
                super::ai::spawn_auto(app.clone(), session_id.clone());
                // Mix the playback audio now, while the user is not waiting
                // on it, so pressing play is instant.
                if let Ok(root) = meetings_root(&app) {
                    if let Ok(dir) = storage::session_dir(&root, &session_id) {
                        if let Err(error) = ensure_playback(&dir) {
                            log::warn!("Could not prepare meeting playback: {error}");
                        }
                    }
                }
            }
        });
    if let Err(error) = spawned {
        state().processing = None;
        emit_status(&app);
        return Err(format!("Could not start processing: {error}"));
    }
    Ok(())
}

/// Stop the current processing attempt. Its recording is kept.
#[tauri::command]
#[specta::specta]
pub fn meet_cancel_processing(app: AppHandle) -> Result<(), String> {
    let attempt = {
        let guard = state();
        let attempt = guard
            .processing
            .as_ref()
            .ok_or("No meeting is being processed")?;
        attempt.cancelled.store(true, Ordering::Release);
        attempt.attempt_id
    };
    app.state::<Arc<TranscriptionManager>>()
        .cancel_grain_meeting(attempt);
    Ok(())
}

/// The newest published transcript of a meeting, if any.
#[tauri::command]
#[specta::specta]
pub fn meet_transcript(
    app: AppHandle,
    session_id: String,
) -> Result<Option<TranscriptRevision>, String> {
    transcript::latest(&storage::session_dir(&meetings_root(&app)?, &session_id)?)
}

/// Rename a saved meeting and return its updated title.
#[tauri::command]
#[specta::specta]
pub fn meet_rename(app: AppHandle, session_id: String, title: String) -> Result<String, String> {
    let dir = storage::session_dir(&meetings_root(&app)?, &session_id)?;
    storage::rename_session(&dir, &title)
}

/// Delete a meeting's audio and transcripts. Refused while it is in use.
#[tauri::command]
#[specta::specta]
pub fn meet_delete(app: AppHandle, session_id: String) -> Result<(), String> {
    let dir = storage::session_dir(&meetings_root(&app)?, &session_id)?;
    {
        let guard = state();
        if guard
            .active
            .as_ref()
            .is_some_and(|r| r.session_id == session_id)
        {
            return Err("Stop the recording before deleting it".into());
        }
        if guard
            .processing
            .as_ref()
            .is_some_and(|a| a.session_id == session_id)
        {
            return Err("Cancel processing before deleting the meeting".into());
        }
    }
    // Only a real session directory is ever removed.
    storage::load_manifest(&dir).map(|_| ()).or_else(|error| {
        if dir.join("manifest.json").exists() {
            Ok(())
        } else {
            Err(error)
        }
    })?;
    std::fs::remove_dir_all(&dir).map_err(|e| format!("Could not delete the meeting: {e}"))
}

/// Make sure a finished meeting's mixed playback file exists and return it.
/// Serialised so the post-transcription build and a play request never write
/// the same temporary file at once.
fn ensure_playback(dir: &std::path::Path) -> Result<PathBuf, String> {
    static BUILDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _building = BUILDING.lock().unwrap_or_else(|e| e.into_inner());
    let manifest = storage::load_manifest(dir)?;
    if manifest.state != SessionState::Recorded {
        return Err("Finish the recording before playing it".into());
    }
    let folder = dir.join("playback");
    std::fs::create_dir_all(&folder)
        .map_err(|e| format!("Could not prepare playback audio: {e}"))?;
    let path = folder.join("meeting.wav");
    if !path.is_file() {
        analysis::write_meeting_playback(dir, &manifest.tracks, &path)?;
    }
    Ok(path)
}

/// The meeting's playback file (built once, normally right after
/// transcription): every track mixed on the meeting clock. Only that one file
/// is opened to the webview.
#[tauri::command]
#[specta::specta]
pub async fn meet_playback_audio(app: AppHandle, session_id: String) -> Result<String, String> {
    let dir = storage::session_dir(&meetings_root(&app)?, &session_id)?;
    let path = tauri::async_runtime::spawn_blocking(move || ensure_playback(&dir))
        .await
        .map_err(|e| e.to_string())??;
    app.asset_protocol_scope()
        .allow_file(&path)
        .map_err(|e| e.to_string())?;
    {
        use tauri_plugin_fs::FsExt;
        let _ = app.fs_scope().allow_file(&path);
    }
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recall_model_priority_uses_only_reviewed_artifacts() {
        let priority = |version: &str, quant: &str| {
            recall_model_priority(&format!(
                "handy-computer/parakeet-tdt-0.6b-{version}-gguf/parakeet-tdt-0.6b-{version}-{quant}.gguf"
            ))
        };
        assert_eq!(priority("v3", "Q4_K_M"), Some(0));
        assert_eq!(priority("v2", "Q8_0"), Some(1));
        assert_eq!(priority("v3", "Q2_K"), None);
        assert_eq!(priority("v1", "Q8_0"), None);
        assert_eq!(
            recall_model_priority(
                "Straylight-dev/fluid-speech-pro-gguf/fluid-speech-pro-Q8_0.gguf"
            ),
            Some(2)
        );
    }

    #[test]
    fn diarizer_is_pinned() {
        assert!(DIARIZER.is_pinned());
    }

    #[test]
    fn event_names_are_stable() {
        assert_eq!(MeetStatusChanged::NAME, "meet-status-changed");
    }

    #[test]
    fn idle_status_is_empty() {
        let status = snapshot(&State::default());
        assert!(
            status.recording.is_none()
                && status.processing.is_none()
                && status.last_error.is_none()
        );
    }
}
