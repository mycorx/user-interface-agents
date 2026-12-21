// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for local `.mcpb` MCP servers and server health.

use crate::state::{McpHealthState, McpLocalServersDir, McpRegistryPath};
use uia_app::mcp_registry;

/// The `.mcpb` local servers this install has approved. The stored record only —
/// the tool list the model receives is always re-queried live at session
/// start (`session::build_executor`), never read from here.
#[tauri::command]
pub fn list_mcp_local_servers(
    state: tauri::State<McpRegistryPath>,
) -> Vec<mcp_registry::LocalServerEntry> {
    mcp_registry::load(&state.0).local_servers
}

/// Validates and extracts a `.mcpb` the frontend's file dialog resolved,
/// then records it — disabled, per `add_local_server`. Every rejection reason is
/// a `BundleError` whose `Display` is written for the user, so it is
/// returned verbatim for the tab to show inline.
///
/// Once `install_bundle` has extracted the files, every remaining failure —
/// `add_local_server` rejecting a duplicate name, or `save` itself failing (a
/// read-only config dir, disk full) — is funneled through one cleanup that
/// deletes `installed.dir`. Either failure alone would otherwise leave an
/// unlisted directory nobody can remove from the UI: `list_mcp_local_servers`
/// would not show it, `remove_mcp_local_server` would say `NoSuchLocalServer`, and a
/// retry would hit `BundleError::AlreadyInstalled`.
#[tauri::command]
pub fn install_mcp_local_server(
    registry_state: tauri::State<McpRegistryPath>,
    local_servers_state: tauri::State<McpLocalServersDir>,
    source_path: String,
) -> Result<mcp_registry::LocalServerEntry, String> {
    let installed =
        uia_mcp::install_bundle(std::path::Path::new(&source_path), &local_servers_state.0)
            .map_err(|e| e.to_string())?;

    let mut registry = mcp_registry::load(&registry_state.0);
    let record = registry
        .add_local_server(installed.name.clone(), installed.version.clone())
        .and_then(|()| mcp_registry::save(&registry_state.0, &registry))
        .map_err(|e| e.to_string())
        .and_then(|()| {
            // The invariant holds — `add_local_server` just pushed this entry — but
            // an IPC handler is the wrong place to prove it with a panic: a
            // violated invariant should surface as a command error the UI can
            // show, not as a crash.
            registry
                .local_servers
                .iter()
                .find(|p| p.name == installed.name)
                .cloned()
                .ok_or_else(|| {
                    format!(
                        "local server {:?} was added to the registry but is missing from it",
                        installed.name
                    )
                })
        });

    match record {
        Ok(entry) => Ok(entry),
        Err(e) => {
            std::fs::remove_dir_all(&installed.dir).ok();
            Err(e)
        }
    }
}

/// Drops the record, the extracted files AND the server's saved-settings
/// keyring entries. The registry owns only the record (see
/// `McpRegistry::remove_local_server`), so the directory and the keyring are
/// `mcp_registry::remove_local_server_and_clear_config`'s responsibility.
#[tauri::command]
pub fn remove_mcp_local_server(
    registry_state: tauri::State<McpRegistryPath>,
    local_servers_state: tauri::State<McpLocalServersDir>,
    name: String,
) -> Result<(), String> {
    mcp_registry::remove_local_server_and_clear_config(
        &registry_state.0,
        &local_servers_state.0,
        &uia_app::secrets::OsKeyring,
        &name,
    )
}

/// Restart-to-apply, like every other MCP change: `build_executor` read the
/// registry once at startup.
#[tauri::command]
pub fn set_mcp_local_server_enabled(
    state: tauri::State<McpRegistryPath>,
    name: String,
    enabled: bool,
) -> Result<(), String> {
    let mut registry = mcp_registry::load(&state.0);
    registry
        .set_local_server_enabled(&name, enabled)
        .map_err(|e| e.to_string())?;
    mcp_registry::save(&state.0, &registry).map_err(|e| e.to_string())
}

/// Adapter over `mcp_registry::describe_local_server`. The logic lives in the
/// lib because this binary is behind `required-features = ["desktop"]`, so
/// nothing written here is reachable by `cargo test --workspace`.
#[tauri::command]
pub fn describe_mcp_local_server(
    registry_state: tauri::State<McpRegistryPath>,
    local_servers_state: tauri::State<McpLocalServersDir>,
    name: String,
) -> Result<mcp_registry::LocalServerDetails, String> {
    let registry = mcp_registry::load(&registry_state.0);
    mcp_registry::describe_local_server(&registry, &local_servers_state.0, &name)
}

/// Adapter over `mcp_registry::describe_local_config`. Sensitive values are
/// never in the return value — only whether one is stored.
#[tauri::command]
pub fn get_mcp_local_server_config(
    registry_state: tauri::State<McpRegistryPath>,
    local_servers_state: tauri::State<McpLocalServersDir>,
    name: String,
) -> Result<Vec<mcp_registry::ConfigFieldView>, String> {
    let registry = mcp_registry::load(&registry_state.0);
    mcp_registry::describe_local_config(
        &registry,
        &local_servers_state.0,
        &uia_app::secrets::OsKeyring,
        &name,
    )
}

/// Restart-to-apply, like every other MCP change. A key left out of `values`
/// is unchanged; `null` (or an empty string) clears it.
#[tauri::command]
pub fn set_mcp_local_server_config(
    registry_state: tauri::State<McpRegistryPath>,
    local_servers_state: tauri::State<McpLocalServersDir>,
    name: String,
    values: std::collections::BTreeMap<String, Option<String>>,
) -> Result<(), String> {
    mcp_registry::save_local_config(
        &registry_state.0,
        &local_servers_state.0,
        &uia_app::secrets::OsKeyring,
        &name,
        values,
    )
}

/// What each server is contributing to the running session.
///
/// Keyed by server name, and absence is meaningful: a name missing from this
/// map was never attempted by the session that is running, either because it
/// was added or enabled since startup or because no session has started. The
/// panel renders that as "pending restart", never as healthy.
///
/// Read when the panel opens. Its contents move underneath it as the session
/// reconnects, so what a long-open panel shows is what was true when it last
/// read — see the Status section of `docs/MCP.md`.
#[tauri::command]
pub fn list_mcp_server_health(
    state: tauri::State<McpHealthState>,
) -> std::collections::BTreeMap<String, uia_app::session::ServerHealth> {
    match state.0.lock() {
        Ok(map) => map.clone(),
        // A poisoned lock means a panic elsewhere already happened; reporting
        // "nothing is known" degrades the panel to pending-restart rather
        // than taking the command down with it.
        Err(_) => Default::default(),
    }
}
