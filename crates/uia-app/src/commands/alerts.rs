// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for MCP alert cards.

use crate::state::{ALERT_WINDOW, AlertCards, LiveAlerts, McpRegistryPath};
use tauri::{AppHandle, Manager};
use uia_app::hud::alert_payload;
use uia_app::mcp_registry;

#[tauri::command]
pub fn get_mcp_alerts(
    state: tauri::State<McpRegistryPath>,
    server: String,
) -> mcp_registry::AlertSettings {
    mcp_registry::load(&state.0).alerts_for(&server)
}

/// Saves and applies at once: `show` and `wake_agent` take effect on the
/// next alert. A changed `alert_resource` is read when the server's feeds are
/// next discovered, which in practice is the next connect.
#[tauri::command]
pub fn set_mcp_alerts(
    state: tauri::State<McpRegistryPath>,
    live: tauri::State<LiveAlerts>,
    server: String,
    alerts: mcp_registry::AlertSettings,
) -> Result<(), String> {
    let mut registry = mcp_registry::load(&state.0);
    if !registry.set_alerts(&server, alerts) {
        return Err(format!("no MCP server named {server}"));
    }
    mcp_registry::save(&state.0, &registry).map_err(|e| e.to_string())?;
    // The stored value, not the argument: `set_alerts` normalises it.
    live.0.apply(&server, &registry.alerts_for(&server));
    Ok(())
}

/// The cards waiting in the `alert` window, oldest first, as
/// `hud::alert_payload` shapes them. The window calls this on load, since
/// Tauri drops events sent before it listens. Reading does not clear them.
#[tauri::command]
pub fn take_pending_alerts(cards: tauri::State<AlertCards>) -> Vec<serde_json::Value> {
    cards
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .cards()
        .map(|(card_id, alert)| alert_payload(card_id, alert))
        .collect()
}

/// Remove the card with `card_id` (from its payload) if it is still queued,
/// hiding the window once none are left. An unknown id changes nothing.
#[tauri::command]
pub fn dismiss_alert(app: AppHandle, cards: tauri::State<AlertCards>, card_id: u64) {
    let empty = {
        let mut cards = cards.0.lock().unwrap_or_else(|e| e.into_inner());
        cards.dismiss(card_id);
        cards.is_empty()
    };
    if empty && let Some(window) = app.get_webview_window(ALERT_WINDOW) {
        let _ = window.hide();
    }
}
