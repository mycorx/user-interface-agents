// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! The MCP alert card window: the `AlertEnv` the coordinator runs against, building the window, and the coordinator task.

use crate::state::{ALERT_HOLD_TIMEOUT, ALERT_WINDOW, AlertCards, HUD_WINDOW};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::{AppHandle, Emitter, Manager};
use uia_app::alerts::{
    AlertEnv, Coordinator, LiveAlertSettings, SessionStateFeed, TextTurns, UiState,
    text_turns_from, ui_state_from,
};
use uia_app::hud::{
    ALERT_WINDOW_HEIGHT, ALERT_WINDOW_WIDTH, MCP_ALERT_EVENT, alert_payload, alert_window_position,
};
use uia_core::session::SessionControl;
use uia_mcp::alert::Alert;

/// The coordinator's window, session and card effects.
pub struct AppAlertEnv {
    pub app: AppHandle,
    pub control: SessionControl,
    pub typed_turn_seen: Arc<AtomicBool>,
}

impl AlertEnv for AppAlertEnv {
    fn ui_state(&self) -> UiState {
        match self.app.get_webview_window(HUD_WINDOW) {
            Some(hud) => ui_state_from(
                hud.is_visible().unwrap_or(false),
                hud.is_minimized().unwrap_or(false),
            ),
            None => UiState::Hidden,
        }
    }

    fn text_turns(&self) -> TextTurns {
        text_turns_from(
            &self.control.text_turn_support(),
            self.typed_turn_seen.load(Ordering::Relaxed),
        )
    }

    fn show_card(&self, alert: Alert) {
        show_alert_card(&self.app, alert);
    }

    fn connect(&self) {
        self.control.request_connect();
    }

    fn disconnect(&self) {
        self.control.request_disconnect();
    }

    fn speak(&self, text: String) -> Result<(), ()> {
        self.control.submit_text_turn(text).map_err(|_| ())?;
        self.typed_turn_seen.store(true, Ordering::Relaxed);
        Ok(())
    }
}

/// Queue a card, open (or reuse) the `alert` window and tell it.
///
/// The window is built hidden on the first card and kept afterwards, hidden
/// whenever the queue empties. A freshly built page misses this event, which
/// is why it reads the queue with `take_pending_alerts` on load.
pub fn show_alert_card(app: &AppHandle, alert: Alert) {
    let cards = app.state::<AlertCards>();
    let card_id = cards
        .0
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push(alert.clone());
    let payload = alert_payload(card_id, &alert);
    let window = match app.get_webview_window(ALERT_WINDOW) {
        Some(window) => window,
        None => match build_alert_window(app) {
            Ok(window) => window,
            Err(e) => {
                eprintln!("uia: cannot open the alert card window: {e}");
                return;
            }
        },
    };
    // Shown without focus: the window is not focusable, so this cannot take
    // the keyboard from whatever the user is typing into.
    if let Err(e) = window.show() {
        tracing::warn!(error = %e, "cannot show the alert card window");
    }
    if let Err(e) = app.emit_to(ALERT_WINDOW, MCP_ALERT_EVENT, payload) {
        tracing::warn!(error = %e, "cannot send the alert to its card window");
    }
}

/// Undecorated, transparent, always on top, on every workspace, never
/// focused and absent from the taskbar, in the top-right corner of the
/// primary monitor's work area, sized for three stacked cards (the page
/// shrinks it to its content with `setSize`, granted in
/// `capabilities/alert.json`).
///
/// v1 limitation: on macOS it is visible on all desktops/Spaces but not
/// guaranteed over another app's full-screen Space. That needs the
/// full-screen-auxiliary collection behaviour or a non-activating panel,
/// which Tauri does not expose, and no AppKit code is added for it.
pub fn build_alert_window(app: &AppHandle) -> tauri::Result<tauri::WebviewWindow> {
    let mut builder = tauri::WebviewWindowBuilder::new(
        app,
        ALERT_WINDOW,
        tauri::WebviewUrl::App("alert.html".into()),
    )
    .title("Alerts")
    .inner_size(ALERT_WINDOW_WIDTH, ALERT_WINDOW_HEIGHT)
    .resizable(false)
    .decorations(false)
    .transparent(true)
    .shadow(false)
    .always_on_top(true)
    .visible_on_all_workspaces(true)
    .skip_taskbar(true)
    .focused(false)
    .focusable(false)
    // A window that never takes focus must still act on the first click.
    .accept_first_mouse(true)
    .visible(false);
    if let Some(monitor) = app.primary_monitor()? {
        let area = monitor.work_area();
        let (x, y) = alert_window_position(
            (area.position.x, area.position.y),
            (area.size.width, area.size.height),
            monitor.scale_factor(),
        );
        builder = builder.position(x, y);
    }
    builder.build()
}

/// Run the alert coordinator: alerts from every server's listener, session
/// state changes, and a 1 s tick for the hold timeout.
///
/// `show` off drops an alert here, before the coordinator (the listener also
/// filters it, but a toggle can land between the two). Alert text is never
/// logged.
pub async fn run_alert_coordinator(
    app: AppHandle,
    control: SessionControl,
    live: Arc<LiveAlertSettings>,
    typed_turn_seen: Arc<AtomicBool>,
    mut alerts: tokio::sync::mpsc::UnboundedReceiver<Alert>,
    mut states: tokio::sync::mpsc::UnboundedReceiver<uia_core::session::State>,
) {
    let env = Arc::new(AppAlertEnv {
        app: app.clone(),
        control,
        typed_turn_seen,
    });
    let mut coordinator = Coordinator::new(env, ALERT_HOLD_TIMEOUT);
    let current = app
        .state::<SessionStateFeed>()
        .snapshot_and_drain(&mut states);
    coordinator.on_state(current, std::time::Instant::now());

    let mut tick = tokio::time::interval(std::time::Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            alert = alerts.recv() => {
                let Some(alert) = alert else { break };
                if !live.shows(&alert.server) {
                    continue;
                }
                let wake_agent = live.wakes_agent(&alert.server);
                coordinator.on_alert(alert, wake_agent, std::time::Instant::now());
            }
            Some(state) = states.recv() => {
                coordinator.on_state(state, std::time::Instant::now());
            }
            _ = tick.tick() => coordinator.on_tick(std::time::Instant::now()),
        }
    }
}
