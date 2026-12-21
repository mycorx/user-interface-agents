// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for the Settings tabs that persist small config files: Foundry, model, language, UI, agent, personas, start at login.

use crate::state::{
    AgentSettingsPath, ConfiguredFoundryEndpoint, ConfiguredTranscriptionLanguage,
    CurrentModelSettings, FoundrySettingsPath, ModelSettingsPath, PersonasPath, UiSettingsPath,
};
use tauri::Manager;
use uia_app::config::TranscriptionLanguage;
use uia_app::settings::{self};

/// Not a secret (see `FoundrySection::endpoint`'s doc comment), so unlike the
/// three commands above this returns the actual value rather than a
/// configured/not-configured bool - the settings UI shows it in a plain text
/// field, not a password one.
#[tauri::command]
pub fn get_foundry_endpoint(
    state: tauri::State<FoundrySettingsPath>,
    configured: tauri::State<ConfiguredFoundryEndpoint>,
) -> Option<String> {
    settings::resolve_foundry_endpoint(configured.0.clone(), settings::load(&state.0))
}

/// Writes the sidecar file `get_foundry_endpoint` reads from - never touches
/// `uia.toml` itself, since `Config` is deliberately load-only (see this
/// module's `settings::save` doc comment). An empty/whitespace-only value
/// clears the sidecar override rather than persisting an empty string, so
/// `resolve_foundry_endpoint` falls back to `uia.toml`'s inline value
/// again.
#[tauri::command]
pub fn set_foundry_endpoint(
    state: tauri::State<FoundrySettingsPath>,
    endpoint: String,
) -> Result<(), String> {
    let trimmed = endpoint.trim();
    let endpoint = if trimmed.is_empty() {
        None
    } else {
        // Checked server-side too, not just in Settings.svelte's own check -
        // the frontend's is UX (instant feedback, no round trip), this one is
        // the actual guarantee that `uia-foundry.json` never ends up
        // holding something `resolve_foundry_endpoint` would happily hand to
        // an HTTP client as a base URL.
        if !settings::is_valid_http_url(trimmed) {
            return Err(format!(
                "{trimmed:?} is not a valid http:// or https:// URL"
            ));
        }
        Some(trimmed.to_string())
    };
    settings::save(&state.0, &settings::FoundrySettings { endpoint }).map_err(|e| e.to_string())
}

/// The Providers tab's initial model values (FD3) - the same values
/// `build_session` already started the session with, not re-derived here
/// from `uia.toml` plus the sidecar separately. `provider` is `"openai"`,
/// `"bedrock"` or `"foundry"` - one arm per engine, including Bedrock,
/// whose id used to be a hardcoded static label with nothing to return.
#[tauri::command]
pub fn get_model(
    state: tauri::State<CurrentModelSettings>,
    provider: String,
) -> Result<String, String> {
    match provider.as_str() {
        "openai" => Ok(state.openai.clone()),
        "bedrock" => Ok(state.bedrock.clone()),
        "foundry" => Ok(state.foundry.clone()),
        "foundry_transcription" => Ok(state.foundry_transcription.clone()),
        other => Err(format!("unknown model provider {other:?}")),
    }
}

/// Writes the sidecar file `get_model` reads from at the *next* startup -
/// same restart-to-switch rule as the engine choice (S18) and FD5: a
/// running session already baked its model choice into `build_session`, and
/// this command does not reach into it live.
#[tauri::command]
pub fn set_model(
    state: tauri::State<ModelSettingsPath>,
    provider: String,
    value: String,
) -> Result<(), String> {
    let trimmed = value.trim();
    // Empty is meaningful for this one field: it turns transcription off.
    if trimmed.is_empty() && provider != "foundry_transcription" {
        return Err("model value must not be empty".to_string());
    }
    let mut settings: settings::ModelSettings = settings::load(&state.0).unwrap_or_default();
    match provider.as_str() {
        "openai" => settings.openai = Some(trimmed.to_string()),
        "bedrock" => settings.bedrock = Some(trimmed.to_string()),
        "foundry" => settings.foundry = Some(trimmed.to_string()),
        "foundry_transcription" => settings.foundry_transcription = Some(trimmed.to_string()),
        other => return Err(format!("unknown model provider {other:?}")),
    }
    settings::save(&state.0, &settings).map_err(|e| e.to_string())
}

/// The transcription language saved for the next launch, read fresh so the
/// picker shows the saved choice rather than this launch's.
#[tauri::command]
pub fn get_transcription_language(
    configured: tauri::State<ConfiguredTranscriptionLanguage>,
    path: tauri::State<ModelSettingsPath>,
) -> TranscriptionLanguage {
    let persisted: Option<settings::ModelSettings> = settings::load(&path.0);
    settings::resolve_transcription_language(configured.0, persisted.as_ref())
}

/// Same restart-to-switch rule as [`set_model`]: the running session already
/// baked its language into `build_session`.
#[tauri::command]
pub fn set_transcription_language(
    path: tauri::State<ModelSettingsPath>,
    language: TranscriptionLanguage,
) -> Result<(), String> {
    let mut settings: settings::ModelSettings = settings::load(&path.0).unwrap_or_default();
    settings.transcription_language = Some(language);
    settings::save(&path.0, &settings).map_err(|e| e.to_string())
}

/// The Visual tab's persisted values, returned raw - no
/// `prefers-color-scheme` fallback logic here (the frontend supplies that
/// when `theme` is absent, see `settings::UiSettings`'s doc comment). Unlike
/// `get_audio_settings`/`get_model`, there is no `uia.toml` counterpart
/// to resolve against, so this reads the sidecar directly rather than a
/// `tauri::State` snapshot from startup - nothing else needs a "state at
/// launch" for a tab that always applies live (FD5).
#[tauri::command]
pub fn get_ui_settings(state: tauri::State<UiSettingsPath>) -> settings::UiSettings {
    settings::load(&state.0).unwrap_or_default()
}

/// Writes the sidecar file `get_ui_settings` reads from. Applies live (FD5)
/// - no restart note here, unlike `set_model`/`set_engine`.
#[tauri::command]
pub fn set_ui_settings(
    state: tauri::State<UiSettingsPath>,
    settings: settings::UiSettings,
) -> Result<(), String> {
    settings::save(&state.0, &settings).map_err(|e| e.to_string())
}

/// The General tab's assistant-identity and app-lifecycle fields (FD9) —
/// read directly from the sidecar rather than a `tauri::State` snapshot,
/// same as `get_ui_settings`, since `always_on_top`/`quit_on_close` are the
/// only fields of this file `main()` also consults, and both of those are
/// restart-to-switch already covered by `CurrentEngine`-style state being
/// unnecessary for a settings *tab* whose job is showing what's on disk.
#[tauri::command]
pub fn get_agent_settings(state: tauri::State<AgentSettingsPath>) -> settings::AgentSettings {
    settings::load(&state.0).unwrap_or_default()
}

/// Writes the sidecar file `get_agent_settings` reads from. `name` is an FD5
/// restart-required field (baked into `build_session`'s system prompt);
/// `always_on_top`/`quit_on_close` are also resolved once at startup (see
/// `main`), so nothing here applies live — same restart note as `set_model`.
#[tauri::command]
pub fn set_agent_settings(
    state: tauri::State<AgentSettingsPath>,
    settings: settings::AgentSettings,
) -> Result<(), String> {
    settings::save(&state.0, &settings).map_err(|e| e.to_string())
}

/// The Personas frame's initial state: the book plus anything `load_personas`
/// had to correct on the way in, so the UI can show why a persona it wrote
/// came back disabled.
#[tauri::command]
pub fn get_personas(state: tauri::State<PersonasPath>) -> serde_json::Value {
    let outcome = uia_app::personas::load_personas(&state.0);
    let avatars = uia_app::personas::avatar_paths(&state.0, &outcome.book);
    serde_json::json!({
        "book": outcome.book,
        "notices": outcome.notices,
        "avatar_paths": avatars,
    })
}

/// Writes the book the frontend edited. Runs it through `LoadOutcome` first
/// so the six-persona cap and the enabled-requires-complete rule are enforced
/// on the way *in* as well as the way out — a frontend bug must not be able
/// to write a book the loader would then have to repair.
#[tauri::command]
pub fn save_personas(
    state: tauri::State<PersonasPath>,
    book: uia_app::personas::PersonaBook,
) -> Result<serde_json::Value, String> {
    let outcome = uia_app::personas::LoadOutcome::from_book(book);
    uia_app::personas::save_personas(&state.0, &outcome.book).map_err(|e| e.to_string())?;
    let avatars = uia_app::personas::avatar_paths(&state.0, &outcome.book);
    Ok(serde_json::json!({
        "book": outcome.book,
        "notices": outcome.notices,
        "avatar_paths": avatars,
    }))
}

/// The HUD's read-only avatar preview, now sourced from the active persona
/// rather than the single global avatar `set_agent_avatar` used to own.
/// `None` when the active persona has no avatar — the HUD already treats a
/// `null` path as "no avatar" (`HudCard.svelte`'s `no-avatar` column).
#[tauri::command]
pub fn get_active_persona_avatar_path(state: tauri::State<PersonasPath>) -> Option<String> {
    let book = uia_app::personas::load_personas(&state.0).book;
    let persona = book.personas.iter().find(|p| p.id == book.active)?;
    let ext = persona.avatar_ext.as_ref()?;
    let path = settings::persona_avatar_path_for(&state.0, &persona.id, ext);
    Some(path.to_string_lossy().to_string())
}

/// Copies the chosen image to this persona's avatar file and admits it to the
/// asset protocol scope, exactly as `set_agent_avatar` did for the single
/// persona — scoped to the one file, never the config directory, since
/// `uia.toml`'s sibling `*.key` credential files must never become reachable
/// through `asset://`.
#[tauri::command]
pub fn set_persona_avatar(
    app: tauri::AppHandle,
    settings_state: tauri::State<AgentSettingsPath>,
    personas_state: tauri::State<PersonasPath>,
    id: String,
    source_path: String,
) -> Result<String, String> {
    let dest =
        settings::copy_agent_avatar(&settings_state.0, &id, std::path::Path::new(&source_path))
            .map_err(|e| e.to_string())?;
    // Copying the image is not choosing it. `avatar_ext` is the only thing
    // that says a persona has an avatar at all, so without this the next
    // `load_personas` reads `None` and the face never appears, with the file
    // sitting on disk the whole time. `copy_agent_avatar` has already
    // lowercased and validated the extension, so it is taken from the
    // destination rather than re-derived from the source.
    let ext = dest
        .extension()
        .and_then(|e| e.to_str())
        .ok_or_else(|| "the copied avatar has no extension".to_string())?;
    uia_app::personas::set_avatar_ext(&personas_state.0, &id, ext).map_err(|e| e.to_string())?;
    app.asset_protocol_scope()
        .allow_file(&dest)
        .map_err(|e| e.to_string())?;
    Ok(dest.to_string_lossy().to_string())
}

/// Whether the app is currently registered to launch at OS login —
/// `tauri-plugin-autostart`'s own `enable()`/`disable()`/`is_enabled()` is
/// the single source of truth (deliberately not mirrored into a sidecar
/// boolean, so this can never disagree with what the OS actually has
/// registered).
#[tauri::command]
pub fn get_start_at_login(app: tauri::AppHandle) -> Result<bool, String> {
    use tauri_plugin_autostart::ManagerExt;
    app.autolaunch().is_enabled().map_err(|e| e.to_string())
}

/// Enables/disables OS-login autostart via the plugin directly.
#[tauri::command]
pub fn set_start_at_login(app: tauri::AppHandle, enabled: bool) -> Result<(), String> {
    use tauri_plugin_autostart::ManagerExt;
    let autostart = app.autolaunch();
    if enabled {
        autostart.enable().map_err(|e| e.to_string())
    } else {
        autostart.disable().map_err(|e| e.to_string())
    }
}
