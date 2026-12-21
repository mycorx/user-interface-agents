// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for provider credentials in the OS secret store.

use uia_app::secrets::SecretStore;

/// Reports whether `account` has a value in the OS keystore - keystore only,
/// not any of the other tiers `resolve_api_key`/`resolve_credentials` fall
/// back to. A credential that resolves from an env var, key file, or inline
/// `uia.toml` value will report as "not configured" here even though it
/// resolves fine for the engine itself: an accurate any-tier check would need
/// the loaded `Config`, which is not `tauri::State`-managed anywhere in this
/// file (only `SettingsPath` and `CurrentEngine` are) and wiring it in is out
/// of scope for this command surface. Never returns the value itself. The
/// settings UI uses this to show "configured" vs "not configured" per field.
#[tauri::command]
pub fn get_secret_status(account: String) -> bool {
    uia_app::secrets::validate_account(&account).is_ok()
        && uia_app::secrets::OsKeyring.get(&account).is_some()
}

/// Writes directly to the OS keystore. The frontend never reads this value
/// back - write-only, matching SP1's rule that the webview never sees
/// credentials.
#[tauri::command]
pub fn set_secret(account: String, value: String) -> Result<(), String> {
    uia_app::secrets::validate_account(&account).map_err(|e| e.to_string())?;
    uia_app::secrets::OsKeyring
        .set(&account, &value)
        .map_err(|e| e.to_string())
}

/// Removes `account` from the OS keystore.
#[tauri::command]
pub fn delete_secret(account: String) -> Result<(), String> {
    uia_app::secrets::validate_account(&account).map_err(|e| e.to_string())?;
    uia_app::secrets::OsKeyring
        .delete(&account)
        .map_err(|e| e.to_string())
}
