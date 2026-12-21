// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for the audio settings and the device lists.

use crate::state::{
    AudioSettingsPath, ConfiguredAudioSettings, CurrentAudioSettings, SessionControlState,
};
use uia_app::config::AudioSection;
use uia_app::settings::{self};

/// The Audio tab's initial values: what is saved, read fresh on every call
/// (see [`settings::saved_audio_settings`]). A Save is also what the running
/// session switches to, so this matches the devices in use once Settings
/// has closed.
#[tauri::command]
pub fn get_audio_settings(
    configured: tauri::State<ConfiguredAudioSettings>,
    path: tauri::State<AudioSettingsPath>,
) -> AudioSection {
    settings::saved_audio_settings(&configured.0, &path.0)
}

/// Writes the sidecar file, then hands whatever changed to the running
/// session. The session applies new devices at the reconnect closing
/// Settings already triggers (or at its next safe point while connected),
/// and a threshold-only change without reopening anything. Saving is the
/// trigger rather than closing, because this is the only place the new
/// values arrive; the close path knows nothing about what changed.
///
/// `input_device`/`output_device` of `None` means "use whatever the OS
/// calls default" (the picker's "Default" option), not "no change" - the
/// frontend always sends its full current selection.
// `#[allow(clippy::too_many_arguments)]`: four are managed states Tauri
// injects and four are the frontend's unchanged arguments; a struct would
// change the IPC shape the frontend sends.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub fn set_audio_settings(
    path: tauri::State<AudioSettingsPath>,
    configured: tauri::State<ConfiguredAudioSettings>,
    current: tauri::State<CurrentAudioSettings>,
    control: tauri::State<SessionControlState>,
    input_device: Option<String>,
    output_device: Option<String>,
    aec_enabled: bool,
    barge_in_threshold: f32,
) -> Result<(), String> {
    settings::save(
        &path.0,
        &settings::AudioSettings {
            input_device,
            output_device,
            aec_enabled: Some(aec_enabled),
            barge_in_threshold: Some(barge_in_threshold),
        },
    )
    .map_err(|e| e.to_string())?;
    let next = settings::saved_audio_settings(&configured.0, &path.0);
    let mut current = current.0.lock().expect("current audio settings mutex");
    let change = settings::retrying_a_failed_swap(
        settings::audio_change(&current, &next),
        control.0.audio_swap_failed(),
    );
    if let Some(swap) = uia_app::session::audio_swap_for(&next, change) {
        control.0.request_audio_swap(swap);
        *current = next;
    }
    Ok(())
}

/// Every input device name the Audio tab sees, from one place
/// per OS. On macOS this is CoreAudio's own list rather than cpal's: the app
/// runs a Voice Processing IO unit, and while it runs cpal lists every
/// speaker as an input too (the unit's echo-reference taps) plus the unit's
/// private aggregate. Each name appears once on every OS.
pub fn input_device_names() -> Result<Vec<String>, uia_core::audio::AudioError> {
    #[cfg(target_os = "macos")]
    {
        uia_audio::coreaudio::list_input_device_names()
    }
    #[cfg(not(target_os = "macos"))]
    {
        uia_audio::input::list_input_devices()
    }
}

/// Output counterpart of [`input_device_names`].
pub fn output_device_names() -> Result<Vec<String>, uia_core::audio::AudioError> {
    #[cfg(target_os = "macos")]
    {
        uia_audio::coreaudio::list_output_device_names()
    }
    #[cfg(not(target_os = "macos"))]
    {
        uia_audio::output::list_output_devices()
    }
}

/// Names for the Audio tab's input-device dropdown, via
/// [`input_device_names`]. On macOS they come from CoreAudio's
/// `kAudioDevicePropertyDeviceNameCFString`, the same name property cpal
/// reports and `uia_audio::coreaudio` resolves `audio.input_device` against.
/// Elsewhere they are cpal's list - see `uia_audio::input::list_input_devices`'s
/// doc comment. Either way a name picked here resolves when opening.
#[tauri::command]
pub fn list_input_devices() -> Result<Vec<String>, String> {
    input_device_names().map_err(|e| e.to_string())
}

/// Names for the Audio tab's output-device dropdown.
#[tauri::command]
pub fn list_output_devices() -> Result<Vec<String>, String> {
    output_device_names().map_err(|e| e.to_string())
}
