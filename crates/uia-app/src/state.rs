// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Managed Tauri state (one newtype per value, so `.manage()` never collides) and the constants shared by `main` and the command modules.

use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager};
use uia_app::alerts::{CardQueue, LiveAlertSettings, SessionStateFeed};
use uia_app::config::{AudioSection, EngineChoice, TranscriptionLanguage};
use uia_app::hud::{STATE_EVENT, state_payload};
use uia_app::updater::UpdaterState;
use uia_core::session::SessionControl;

pub const HUD_WINDOW: &str = "hud";
/// The MCP alert card window, built on the first card (see `show_alert_card`).
pub const ALERT_WINDOW: &str = "alert";
/// How long a held alert waits for the agent before it is no longer spoken.
pub const ALERT_HOLD_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
pub const OPEN_SETTINGS_EVENT: &str = "uia://open-settings";

/// The path `set_engine` persists to — `tauri::State`-managed so the command
/// handler doesn't need to re-derive it from cwd on every call. A newtype,
/// not a bare `PathBuf`, because `tauri::State` is keyed by type and a raw
/// `PathBuf` in `.manage()` would collide with any other path someone adds
/// later.
pub struct SettingsPath(pub PathBuf);

/// The path `set_foundry_endpoint` persists to — same rationale as
/// [`SettingsPath`], kept as its own newtype rather than reusing it since the
/// two commands persist to different sidecar files (`uia-engine.json` vs
/// `uia-foundry.json`).
pub struct FoundrySettingsPath(pub PathBuf);

/// Where the conversation store lives, or `None` when the user has memory
/// turned off. Same newtype-not-`PathBuf` rationale as the paths above.
///
/// `None` is the *resolved* setting rather than "path unknown", which is what
/// lets `get_history` tell "memory is off" apart from "nothing recorded yet"
/// — two empty histories that mean entirely different things to a reader.
pub struct ConversationStorePath(pub Option<PathBuf>);

/// The handle onto the running session (`uia_core::session::control`).
/// A newtype for the same reason as the paths above — `tauri::State` is keyed
/// by type — and `.manage()`d rather than reached for through the session task
/// because that task owns the `Session` by value and never gives it back.
/// Created in `main` before the builder, so the commands below have something
/// to talk to from the first frame the webview renders, and cloned into the
/// session once `build_session` has produced one; both copies are the same
/// switch.
pub struct SessionControlState(pub SessionControl);

/// The engine choice this launch actually resolved and started a session
/// with — `tauri::State`-managed so `get_engine` can hand it back on request
/// (S21) rather than relying solely on the one-shot `ENGINE_EVENT` emitted
/// from `setup()`, which a webview that hasn't finished registering its
/// `listen()` yet can miss outright (Tauri does not buffer events for
/// listeners that attach late). A request/response command cannot race that
/// way: nothing can call it before the value exists, and the app never calls
/// it before the value is set.
pub struct CurrentEngine(pub EngineChoice);

/// `uia.toml`'s `engine.default`, read once at startup: what
/// `get_saved_engine` falls back to when no choice has been saved.
pub struct ConfiguredEngine(pub EngineChoice);

/// `uia.toml`'s inline `[foundry] endpoint`, read once at startup - the
/// half of `resolve_foundry_endpoint`'s precedence that `get_foundry_endpoint`
/// can't re-derive on its own since `Config` itself is not `tauri::State`-
/// managed (see `get_secret_status`'s doc comment for why).
pub struct ConfiguredFoundryEndpoint(pub Option<String>);

/// The path `set_audio_settings` persists to — same rationale as
/// [`SettingsPath`]/[`FoundrySettingsPath`].
pub struct AudioSettingsPath(pub PathBuf);

/// `uia.toml`'s raw `[audio]` section, before the sidecar is applied, read
/// once at startup. `get_audio_settings` layers the sidecar over it on each
/// call, the same split as [`ConfiguredFoundryEndpoint`].
pub struct ConfiguredAudioSettings(pub AudioSection);

/// The audio settings the running session uses: the resolved `[audio]` at
/// launch, then whatever the last Save that changed something switched it
/// to. `set_audio_settings` compares a Save against it to decide what the
/// session has to redo, and reopens anyway while the last swap failed.
pub struct CurrentAudioSettings(pub Mutex<AudioSection>);

/// The path `set_agent_settings` persists to — same
/// rationale as [`SettingsPath`]/[`FoundrySettingsPath`]/[`AudioSettingsPath`].
pub struct AgentSettingsPath(pub PathBuf);

/// The path `set_model` persists to — same rationale as
/// [`SettingsPath`]/[`FoundrySettingsPath`]/[`AudioSettingsPath`].
pub struct ModelSettingsPath(pub PathBuf);

/// The OpenAI model id, Bedrock model id and Foundry deployment name this
/// launch actually resolved (FD3) — the three `config.*` fields after
/// [`settings::resolve_openai_model`]/[`settings::resolve_bedrock_model`]/
/// [`settings::resolve_foundry_model`] have already been applied (see
/// `main`), so `get_model` hands back the same values `build_session` used.
/// Same request/response rationale as [`CurrentEngine`].
/// `uia.toml`'s `[transcription] language`, before the sidecar is applied, so
/// the picker can show what the next launch will use.
pub struct ConfiguredTranscriptionLanguage(pub TranscriptionLanguage);

pub struct CurrentModelSettings {
    pub openai: String,
    pub bedrock: String,
    pub foundry: String,
    pub foundry_transcription: String,
}

/// The path `set_ui_settings` persists to — same rationale as
/// [`SettingsPath`]/[`FoundrySettingsPath`]/[`AudioSettingsPath`].
pub struct UiSettingsPath(pub PathBuf);

/// `uia-personas.json`. Same newtype-per-path reason as [`SettingsPath`]: a
/// bare `PathBuf` in `.manage()` collides with every other managed path.
pub struct PersonasPath(pub PathBuf);

/// `uia-mcp.json`. Same newtype-per-path reason as [`SettingsPath`]: a bare
/// `PathBuf` in `.manage()` collides with every other managed path.
pub struct McpRegistryPath(pub PathBuf);

/// Where installed `.mcpb` bundles live, one directory per local server.
pub struct McpLocalServersDir(pub PathBuf);

/// What each MCP server is contributing to this session.
///
/// Written on the spawned session task — by `session::build_executor` when it
/// connects, and again by the router's listing observer on every
/// `Session::connect` — and read by `list_mcp_server_health`. Not a probe: a
/// server added or enabled after startup is simply absent from the map until
/// the next launch.
pub struct McpHealthState(pub uia_app::session::McpHealth);

/// Each server's alert settings as the running app applies them;
/// `set_mcp_alerts` writes through to it.
pub struct LiveAlerts(pub Arc<LiveAlertSettings>);

/// The cards the `alert` window shows, oldest first.
pub struct AlertCards(pub Mutex<CardQueue>);

/// Whether a typed turn has been accepted this run, which is what lets an
/// engine whose typed-turn support is `Unknown` open a session for an alert.
pub struct TypedTurnSeen(pub Arc<AtomicBool>);

pub fn emit_state(app: &AppHandle, state: uia_core::session::State) {
    app.state::<UpdaterState>().set_session_state(state);
    app.state::<SessionStateFeed>().set(state);
    let _ = app.emit(STATE_EVENT, state_payload(state));
}
