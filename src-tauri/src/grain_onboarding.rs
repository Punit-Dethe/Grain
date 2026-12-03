//! [GRAIN] Where a launching app should land: onboarding, permissions, or the app.
//!
//! This decision used to live in `App.tsx`, spread across an async function, two
//! pieces of React state and a `platform()` string compared in TypeScript. Three
//! things were wrong with that:
//!
//! 1. **It is not a rendering decision.** "Does this machine have a usable model
//!    and the permissions to record" is a fact about the machine. The UI's job
//!    is to draw the answer, not to derive it.
//! 2. **It is per-platform, and upstream fixes it in Rust.** Handy's macOS and
//!    Windows permission work lands in `commands/audio.rs` and the permissions
//!    plugin. A copy of the gating logic in TSX means every such fix has to be
//!    re-read and re-applied by hand on our side.
//! 3. **The UI 2.0 rewrite would have had to reimplement it from scratch**, from
//!    a shape that mixed policy with `useState` calls — which is exactly how the
//!    silent regressions get introduced.
//!
//! The permission checks themselves are the plugin's own Rust functions, not a
//! reimplementation: `tauri_plugin_macos_permissions` exports them directly and
//! already returns `true` off-macOS, so the frontend was paying an IPC hop to
//! reach code we can call in-process.
//!
//! # A query with one side effect, on purpose
//!
//! When permissions are what is blocking, the main window has to be revealed —
//! Grain can start hidden, and a permission prompt behind an invisible window is
//! a hang from the user's point of view. That reveal happens here rather than
//! being returned as a flag for the UI to honour, because it must happen
//! identically in the old shell and the new one, and a flag is something a
//! rewrite can forget to read.

use serde::{Deserialize, Serialize};
use specta::Type;
use std::sync::Arc;
use tauri::{AppHandle, Manager, State};

use crate::managers::model::ModelManager;
use crate::settings::get_settings;

/// Which screen the app should open on.
#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
#[serde(rename_all = "snake_case")]
pub enum OnboardingStep {
    /// Permissions screen — either first-run, or a returning user who has since
    /// had a permission revoked.
    Accessibility,
    /// Choose and download the models for a new user.
    Model,
    /// Choose the everyday capture mode and configure its real global shortcut.
    Shortcuts,
    /// Nothing in the way; show the app.
    Done,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Type)]
pub struct OnboardingState {
    pub step: OnboardingStep,
    /// Has models already. Decides where "permissions granted" goes next: a
    /// returning user goes straight to the app, a new user picks a model first.
    pub is_returning_user: bool,
    /// True when `step` is `Accessibility` *because a permission is missing*
    /// rather than because this is a first run. Lets the UI say "Grain lost
    /// microphone access" instead of "welcome".
    pub blocked_on_permissions: bool,
}

#[cfg(debug_assertions)]
pub(crate) fn force_onboarding_for_development() -> bool {
    std::env::var_os("GRAIN_FORCE_ONBOARDING")
        .is_some_and(|value| !value.is_empty() && value != "0")
}

#[cfg(not(debug_assertions))]
pub(crate) fn force_onboarding_for_development() -> bool {
    false
}

/// Are the permissions Grain needs in place?
///
/// `None` means "could not tell" — a probe failed, or the platform does not
/// expose the answer. Unknown is deliberately NOT treated as denied: the old
/// TSX swallowed probe errors and continued into the app so the user could fix
/// it there, and blocking a working install behind an unanswerable question is
/// the worse failure.
async fn permissions_ok(app: &AppHandle) -> Option<bool> {
    let _ = app;

    #[cfg(target_os = "macos")]
    {
        let accessibility = tauri_plugin_macos_permissions::check_accessibility_permission().await;
        let microphone = tauri_plugin_macos_permissions::check_microphone_permission().await;
        return Some(accessibility && microphone);
    }

    #[cfg(target_os = "windows")]
    {
        use crate::commands::audio::PermissionAccess;
        let status = crate::commands::audio::get_windows_microphone_permission_status();
        if !status.supported {
            return None;
        }
        // Only an explicit "deny" blocks. `Unknown` is the common case on a
        // machine that has simply never been asked.
        return Some(status.overall_access != PermissionAccess::Denied);
    }

    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    None
}

/// Decide where the app should open. See the module docs for the window reveal.
#[tauri::command]
#[specta::specta]
pub async fn resolve_onboarding_state(
    app: AppHandle,
    model_manager: State<'_, Arc<ModelManager>>,
) -> Result<OnboardingState, String> {
    // The separately identified, isolated acceptance host exercises the real
    // management UI without downloading an ASR model or using a microphone.
    // Its startup guard rejects ordinary app IDs and release builds.
    if cfg!(feature = "agent-harness") {
        return Ok(OnboardingState {
            step: OnboardingStep::Done,
            is_returning_user: true,
            blocked_on_permissions: false,
        });
    }
    if force_onboarding_for_development() {
        return Ok(OnboardingState {
            step: OnboardingStep::Accessibility,
            is_returning_user: false,
            blocked_on_permissions: false,
        });
    }

    let has_models = model_manager
        .get_available_models()
        .iter()
        .any(|m| m.is_downloaded);

    if !has_models {
        // A new user meets permissions first, then the model picker. Nothing to
        // reveal: onboarding shows the window itself.
        return Ok(OnboardingState {
            step: OnboardingStep::Accessibility,
            is_returning_user: false,
            blocked_on_permissions: false,
        });
    }

    let completed = get_settings(&app).onboarding_completed;
    if permissions_ok(&app).await == Some(false) {
        if let Err(e) = crate::show_main_window_command(app.clone()).await {
            log::warn!("failed to reveal main window for permission onboarding: {e}");
        }
        return Ok(onboarding_after_model_check(completed, true));
    }

    Ok(onboarding_after_model_check(completed, false))
}

fn onboarding_after_model_check(completed: bool, permissions_blocked: bool) -> OnboardingState {
    OnboardingState {
        step: if permissions_blocked {
            OnboardingStep::Accessibility
        } else if completed {
            OnboardingStep::Done
        } else {
            OnboardingStep::Model
        },
        is_returning_user: completed,
        blocked_on_permissions: permissions_blocked,
    }
}

/// Setup is finished, so the app runtime (shortcuts, input controller) may
/// start without waiting for the UI. Mirrors the `Done` step of
/// [`resolve_onboarding_state`] minus its async permission probe; a denied
/// Windows microphone is handled by the caller's forced-onboarding check.
pub(crate) fn setup_finished(app: &AppHandle) -> bool {
    if cfg!(feature = "agent-harness") {
        return true;
    }
    if force_onboarding_for_development() || !get_settings(app).onboarding_completed {
        return false;
    }
    app.try_state::<Arc<ModelManager>>().is_some_and(|models| {
        models
            .get_available_models()
            .iter()
            .any(|model| model.is_downloaded)
    })
}

pub(crate) fn complete_setup(app: &AppHandle) -> Result<(), String> {
    app.state::<Arc<grain_core::AppContext>>()
        .complete_onboarding()
        .map_err(|error| format!("Could not save setup: {error}"))
}

/// Where "permissions granted" leads. A returning user already has a model, so
/// the remaining setup would be a dead path; a new user downloads models next.
#[tauri::command]
#[specta::specta]
pub fn onboarding_step_after_permissions(is_returning_user: bool) -> OnboardingStep {
    if is_returning_user {
        OnboardingStep::Done
    } else {
        OnboardingStep::Model
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn downloaded_models_do_not_complete_an_unfinished_setup() {
        let state = onboarding_after_model_check(false, false);
        assert_eq!(state.step, OnboardingStep::Model);
        assert!(!state.is_returning_user);
    }

    #[test]
    fn permission_recovery_resumes_the_correct_setup_owner() {
        for completed in [false, true] {
            let state = onboarding_after_model_check(completed, true);
            assert_eq!(state.step, OnboardingStep::Accessibility);
            assert!(state.blocked_on_permissions);
            assert_eq!(state.is_returning_user, completed);
            assert_eq!(
                onboarding_step_after_permissions(state.is_returning_user),
                if completed {
                    OnboardingStep::Done
                } else {
                    OnboardingStep::Model
                },
            );
        }
        assert_eq!(
            onboarding_after_model_check(true, false).step,
            OnboardingStep::Done
        );
    }

    #[test]
    fn returning_users_skip_the_remaining_setup() {
        assert_eq!(
            onboarding_step_after_permissions(true),
            OnboardingStep::Done
        );
        assert_eq!(
            onboarding_step_after_permissions(false),
            OnboardingStep::Model
        );
    }
}
