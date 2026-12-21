// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands that move and size the HUD and alert windows.

use uia_app::hud::{WindowAction, cursor_in_window, fit_in_work_area, window_action_for};
use uia_core::activation::ActivationEvent;

/// A window position in physical pixels, as `outerPosition()` gives it.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct WindowPoint {
    pub x: i32,
    pub y: i32,
}

/// Moves the calling window to `to` (or leaves it where it is), then into
/// its monitor's work area, and returns where it ended up. `CardDeck.svelte`
/// calls it after every resize: the deck grows from its top-left corner, so
/// a HUD parked near the right or bottom edge would otherwise open Settings
/// or History partly off screen, out of reach of the mouse. The geometry is
/// `hud::fit_in_work_area`, tested.
#[tauri::command]
pub fn place_hud_window(
    window: tauri::WebviewWindow,
    to: Option<WindowPoint>,
) -> Result<WindowPoint, String> {
    let at = match to {
        Some(point) => point,
        None => {
            let pos = window.outer_position().map_err(|e| e.to_string())?;
            WindowPoint { x: pos.x, y: pos.y }
        }
    };
    let monitor = match window.monitor_from_point(f64::from(at.x), f64::from(at.y)) {
        Ok(Some(monitor)) => Some(monitor),
        _ => window
            .current_monitor()
            .ok()
            .flatten()
            .or_else(|| window.primary_monitor().ok().flatten()),
    };
    let size = window.outer_size().map_err(|e| e.to_string())?;
    let (x, y) = match monitor {
        Some(monitor) => {
            let area = monitor.work_area();
            fit_in_work_area(
                (at.x, at.y),
                (size.width, size.height),
                (area.position.x, area.position.y),
                (area.size.width, area.size.height),
            )
        }
        None => (at.x, at.y),
    };
    window
        .set_position(tauri::PhysicalPosition::new(x, y))
        .map_err(|e| e.to_string())?;
    Ok(WindowPoint { x, y })
}

/// Where the cursor is inside the calling window, in logical pixels. The
/// alert window never takes focus, and WebKit on macOS only tracks the mouse
/// in the key window, so without this its cards never see a hover until they
/// are clicked. `AlertCard.svelte` polls it while cards are up. The maths is
/// `hud::cursor_in_window`, tested.
#[tauri::command]
pub fn alert_cursor_position(window: tauri::WebviewWindow) -> Result<(f64, f64), String> {
    let cursor = window.cursor_position().map_err(|e| e.to_string())?;
    let position = window.outer_position().map_err(|e| e.to_string())?;
    let scale = window.scale_factor().map_err(|e| e.to_string())?;
    Ok(cursor_in_window(
        (cursor.x, cursor.y),
        (position.x, position.y),
        scale,
    ))
}

/// Applies an [`ActivationEvent`] to the HUD window. The decision itself lives
/// in `hud::window_action_for`, which is tested; this is only the `tauri` call.
pub fn apply_to_window(window: &tauri::WebviewWindow, event: ActivationEvent) -> tauri::Result<()> {
    match window_action_for(event) {
        WindowAction::Show => window.show(),
        WindowAction::Hide => window.hide(),
        WindowAction::Toggle => {
            if window.is_visible().unwrap_or(false) {
                window.hide()
            } else {
                window.show()
            }
        }
        WindowAction::None => Ok(()),
    }
}
