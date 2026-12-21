// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands that drive the live session: engine, capture, connection, typed turns, history.

use crate::state::{
    ConfiguredEngine, ConversationStorePath, CurrentEngine, SessionControlState, SettingsPath,
    TypedTurnSeen,
};
use std::str::FromStr;
use std::sync::atomic::Ordering;
use uia_app::config::EngineChoice;
use uia_app::settings::{self};

/// Persists the selector's choice for the *next* launch. Restart-to-switch
/// (S18; PLAN.md amended): this does not touch the running session, and
/// `App.svelte` tells the user to restart after calling it. All decision
/// logic (the wire-string parse, the file write) lives in
/// `config::EngineChoice::from_str` and `settings::save`, both tested; this
/// is only the `tauri::command` glue, per this file's own header note.
#[tauri::command]
pub fn set_engine(state: tauri::State<SettingsPath>, engine: String) -> Result<(), String> {
    let choice = EngineChoice::from_str(&engine)?;
    settings::save(&state.0, &settings::EngineSettings { engine: choice })
        .map_err(|e| e.to_string())
}

/// Returns the engine this launch actually started with, as a request/response
/// call rather than the `ENGINE_EVENT` fired once in `setup()` — see
/// `CurrentEngine`'s doc comment for why the emit alone is race-prone.
/// `App.svelte` calls this on mount so the selector highlights the engine
/// that is actually connected, not whatever the frontend's own default was
/// before any event (if any) arrived.
#[tauri::command]
pub fn get_engine(state: tauri::State<CurrentEngine>) -> &'static str {
    state.0.as_wire()
}

/// The engine choice saved for the next launch, read fresh, for the
/// Providers tab (see [`settings::saved_engine_choice`]). The HUD keeps
/// `get_engine`: it shows what is connected.
#[tauri::command]
pub fn get_saved_engine(
    configured: tauri::State<ConfiguredEngine>,
    path: tauri::State<SettingsPath>,
) -> &'static str {
    settings::saved_engine_choice(configured.0, &path.0).as_wire()
}

/// Gates capture *forwarding* on the running session — the mic button's
/// backend (PLAN.md FD6, FD11, FD15). Not activation: the session stays
/// connected and listening either way, and nothing here starts, stops or
/// reconnects it. Infallible and instant by construction — the handle is an
/// atomic flag the capture loop reads once per frame, so there is no channel
/// to be full and no task to be blocked, which is what lets a push-to-talk
/// button call this on every mouse-down and mouse-up.
#[tauri::command]
pub fn set_capture_enabled(state: tauri::State<SessionControlState>, enabled: bool) {
    state.0.set_capture_enabled(enabled);
    // Unmuting means "I want to talk", and there may be no connection to talk
    // over. Not at launch any more -- the app starts connected -- but Settings
    // drops the session while it is open (`CardDeck.svelte`), and a transport
    // failure can leave it parked. Without this the mic button is dead in
    // exactly those cases: capture ungates, frames go nowhere, nothing
    // happens, and the user has no way to tell why.
    //
    // Deliberately one-way. Muting does NOT disconnect: a mid-conversation
    // mute is a pause, and making it drop the session would turn every pause
    // into a reconnect. Dropping the connection is for Settings and the idle
    // deadline, both of which say something stronger than "quiet for a moment".
    if enabled {
        state.0.request_connect();
    }
}

/// Reads the gate back, for the same reason `get_engine` exists: the webview
/// reloads (dev-server HMR, a settings round trip) and must be able to render
/// the mic button in the state the session is actually in rather than assuming
/// its own default.
#[tauri::command]
pub fn get_capture_enabled(state: tauri::State<SessionControlState>) -> bool {
    state.0.capture_enabled()
}

/// Ask the running session to hold or drop its engine connection -- the
/// backend for dropping it while Settings is open, and for a user who wants
/// the app resident without a live session.
///
/// Unlike the capture gate this is not free: reconnecting costs a fresh
/// connect. It is for deliberate gestures, not anything per-frame.
#[tauri::command]
pub fn set_connection_wanted(state: tauri::State<SessionControlState>, wanted: bool) {
    if wanted {
        state.0.request_connect();
    } else {
        state.0.request_disconnect();
    }
}

/// Reads the gate back, for the same reason `get_capture_enabled` exists: the
/// webview reloads and must render the state the session is actually in.
#[tauri::command]
pub fn get_connection_wanted(state: tauri::State<SessionControlState>) -> bool {
    state.0.connection_wanted()
}

/// Submits a user turn as text rather than audio (PLAN.md S4) — the full
/// HUD's text input's backend. Reaches the running session through the same
/// handle `set_capture_enabled` uses, but as a queued message rather than a
/// flag: unlike the mic gate, this carries a payload and is rare enough
/// (user-typed, not per-frame) to afford a channel hop before the run loop
/// calls the engine. All three engines have a text-input path as of S1
/// (Bedrock's is Nova 2 Sonic's cross-modal text turn, PLAN.md FD7/FD8); a
/// turn that still fails surfaces as an `Err` string from the engine, not
/// from this command, which only reports whether the turn was *queued*.
#[tauri::command]
pub fn send_typed_turn(
    state: tauri::State<SessionControlState>,
    seen: tauri::State<TypedTurnSeen>,
    text: String,
) -> Result<(), String> {
    state.0.submit_text_turn(text).map_err(|e| e.to_string())?;
    seen.0.store(true, Ordering::Relaxed);
    Ok(())
}

/// The running session's typed-turn capability (PLAN.md FD2, S0), as the flat
/// payload `hud::text_turn_support_payload` defines — the same shape
/// `TEXT_TURN_SUPPORT_EVENT` carries, so a consumer has one thing to parse
/// rather than two. Request/response for the same reason `get_engine` exists:
/// the webview reloads (HMR, a settings round trip) and must be able to
/// render the control in the state the session is actually in rather than
/// waiting for a change that may never come. S3 is what consumes it.
#[tauri::command]
pub fn get_text_turn_support(state: tauri::State<SessionControlState>) -> serde_json::Value {
    uia_app::hud::text_turn_support_payload(&state.0.text_turn_support())
}

/// The stored conversation, oldest exchange first, for the history card.
///
/// Read from disk rather than from the running session: the session owns its
/// `FileMemory` by value and never gives it back, and the store is appended on
/// every completed exchange, so loading it here is both possible and current.
/// The cost is that an exchange still in progress is absent until it flushes,
/// which is the right answer for a "conversation so far" view and avoids a
/// second source of truth.
///
/// `enabled` distinguishes the two empty histories: memory turned off, versus
/// memory on with nothing recorded yet. They look identical in `turns` and
/// mean opposite things to a reader.
///
/// Either half of an exchange may be absent. Everything recorded before the
/// session began asking engines to transcribe the user has an assistant half
/// and nothing else, and nothing can backfill it.
#[tauri::command]
pub fn get_history(state: tauri::State<ConversationStorePath>) -> serde_json::Value {
    let Some(path) = state.0.clone() else {
        return serde_json::json!({ "enabled": false, "turns": [] });
    };
    let turns: Vec<serde_json::Value> = uia_app::memory::FileMemory::load(path)
        .turns()
        .into_iter()
        .map(|t| serde_json::json!({ "user": t.user, "assistant": t.assistant }))
        .collect();
    serde_json::json!({ "enabled": true, "turns": turns })
}
