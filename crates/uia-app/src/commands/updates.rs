// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for the auto-updater.

use tauri::AppHandle;
use uia_app::updater::{self, CheckTrigger, UpdateStatus, UpdaterState};

/// The running version plus the last update status, for a card that mounts
/// after the last `uia://update` event fired (Tauri does not buffer events).
#[derive(serde::Serialize)]
pub struct UpdateSnapshot {
    pub current_version: String,
    pub status: UpdateStatus,
}

#[tauri::command]
pub fn get_update_status(app: AppHandle, state: tauri::State<UpdaterState>) -> UpdateSnapshot {
    UpdateSnapshot {
        current_version: app.package_info().version.to_string(),
        status: state.status(),
    }
}

/// The manual check behind Settings' "Check now" and the tray item. Works
/// whether or not automatic checks are on.
#[tauri::command]
pub async fn check_for_update(app: AppHandle) -> UpdateStatus {
    updater::check_now(&app, CheckTrigger::Manual).await
}

/// Refused (Err) while the assistant is mid-turn; see `updater::may_install`.
#[tauri::command]
pub async fn install_update(app: AppHandle) -> Result<(), String> {
    updater::install(&app).await
}
