// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

// The desktop shell entry point: the overlay, the global hotkey and tray (S13),
// plus the real session — audio devices, the configured engine, MCP tools —
// composed from `Config` and driven by `Session::run` (S14).
//
// This file is only wiring. The Tauri commands live in `commands/`, the managed
// state in `state.rs` and the alert card window in `alert_window.rs`. Anything
// that is a decision lives in `hud.rs`, `session.rs`, `config.rs` and
// `activation_desktop.rs`, which have tests that run without a display.
// `--features desktop` needs the GTK/WebKit dev packages (see CI's
// `desktop-build` job); without them this file is not compiled at all.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alert_window;
mod commands;
mod state;

use crate::alert_window::run_alert_coordinator;
use crate::commands::window::apply_to_window;
use crate::state::{
    AgentSettingsPath, AlertCards, AudioSettingsPath, ConfiguredAudioSettings, ConfiguredEngine,
    ConfiguredFoundryEndpoint, ConfiguredTranscriptionLanguage, ConversationStorePath,
    CurrentAudioSettings, CurrentEngine, CurrentModelSettings, FoundrySettingsPath, HUD_WINDOW,
    LiveAlerts, McpHealthState, McpLocalServersDir, McpRegistryPath, ModelSettingsPath,
    OPEN_SETTINGS_EVENT, PersonasPath, SessionControlState, SettingsPath, TypedTurnSeen,
    UiSettingsPath, emit_state,
};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::menu::{MenuBuilder, MenuItemBuilder};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager};
use uia_app::activation_desktop::{self, DEFAULT_ACCELERATOR, activation_event_for_menu_id};
use uia_app::alerts::{CardQueue, LiveAlertSettings, SessionStateFeed};
use uia_app::config::Config;
use uia_app::hud::{
    CONNECTION_EVENT, ENGINE_EVENT, ERROR_EVENT, LEVEL_EVENT, LEVEL_INTERVAL,
    TEXT_TURN_SUPPORT_EVENT, TURN_EVENT, WaitingNotice, connection_payload, engine_payload,
    error_payload, level_payload,
};
use uia_app::mcp_registry;
use uia_app::oauth_flow;
use uia_app::session::build_session;
use uia_app::settings::{
    self, agent_settings_path_for, audio_settings_path_for, foundry_settings_path_for,
    model_settings_path_for, settings_path_for, ui_settings_path_for,
};
use uia_app::updater::{self, CheckTrigger, UpdaterState};
use uia_core::activation::{Activation, ActivationEvent, ChannelActivation};
use uia_core::session::SessionControl;
use uia_mcp::alert::Alert;

fn main() {
    // The release smoke test (scripts/smoke/) runs the installed binary as
    // `uia --smoke` and needs only the exit code. First of all, before config,
    // the WSL guard or Tauri: reaching this line at all is the proof that the
    // binary started and linked.
    if uia_app::smoke::is_smoke_invocation(std::env::args()) {
        std::process::exit(0);
    }

    // Before anything else, including config: the Linux .deb will be
    // launched from a WSL shell by someone who has one open, and every failure
    // that follows (GTK with no display, cpal with no capture device) names
    // something other than the actual problem. The decision itself lives in
    // `wsl`, where it is a pure function with real tests; this is only the
    // wiring. Linux-only — the Windows MSI is the supported path there, and
    // macOS cannot be WSL.
    #[cfg(target_os = "linux")]
    {
        let facts = uia_app::wsl::WslFacts::from_environment();
        if uia_app::wsl::decide(&facts.evidence()) == uia_app::wsl::WslDecision::Block {
            eprintln!("{}", uia_app::wsl::WSL_BLOCK_MESSAGE);
            std::process::exit(1);
        }
    }

    // Loaded before the UI exists so a bad config is a startup failure with a
    // readable message, not a session that connects and then does nothing. A
    // missing file is fine — every field has a default — but a malformed or
    // invalid one is not.
    //
    // Where it is loaded from is `paths`' decision, not this function's. The
    // upward search that used to live here still happens there, and still
    // matters for the same reason: the Tauri CLI launches this binary from
    // `crates/uia-app` so that `tauri.conf.json`'s relative paths resolve,
    // not from the repo root where `uia.toml` is documented to live.
    // One decision, made once: a checkout with a uia.toml keeps its files
    // beside that file; anything else -- a packaged install -- uses the
    // per-user uia-client directory. See `paths` for the precedence rules.
    let location = uia_app::paths::resolve();
    if let Err(e) = uia_app::paths::ensure_dir(&location) {
        eprintln!(
            "uia: cannot create {}: {e}",
            location.config_dir().display()
        );
    }
    // Right after the per-user directory exists, before anything else has
    // much to say: a packaged build launched without a terminal would
    // otherwise lose every message below. See `logging`.
    if let Some(log) = uia_app::logging::init(&location) {
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            log = %log.display(),
            "uia started"
        );
    }
    let config_path = location.config_file();
    // A missing uia.toml is not an error -- every Config field defaults, and
    // in User mode there is none until the user writes one. A malformed one
    // still exits: starting on silent defaults would hide a real mistake in
    // a file the user did write.
    let mut config = if config_path.exists() {
        Config::load(&config_path).unwrap_or_else(|e| {
            eprintln!("uia: {}: {e}", config_path.display());
            std::process::exit(1);
        })
    } else {
        Config::default()
    };

    // Opportunistic, non-destructive: copies any plaintext-resolved
    // credential (env/file/inline) into the OS keystore the first time it is
    // empty, so subsequent runs prefer the keystore. Reuses this same
    // `OsKeyring` instance below rather than constructing a second one.
    let store = uia_app::secrets::OsKeyring;
    uia_app::config::migrate_plaintext_credentials_into_keystore(&config, &store);

    // Sibling of the discovered `uia.toml`, or `./uia-engine.json` when
    // no config file exists at all (every `Config` field defaults, so a
    // missing `uia.toml` is not itself fatal — the engine settings file
    // must tolerate the same case).
    let settings_path = settings_path_for(&config_path);
    // The persisted UI choice wins over `uia.toml`'s `engine.default` —
    // see `settings::resolve_engine_choice`. Read once at startup: this is
    // restart-to-switch (S18), not live switching: the session never looks
    // at the file again. Only the Providers tab re-reads it, to show what
    // was saved (`get_saved_engine`).
    let configured_engine = config.engine.default;
    let engine_choice =
        settings::resolve_engine_choice(configured_engine, settings::load(&settings_path));

    let foundry_settings_path = foundry_settings_path_for(&config_path);
    let configured_foundry_endpoint = config.foundry.resolve_endpoint();
    // `engine_for` reads the endpoint from `config.foundry`, so the UI-saved
    // value in `uia-foundry.json` has to be applied to it here, as the audio
    // and model sidecars are below. Without this the Providers tab showed a
    // saved endpoint that the session never used ("no Foundry endpoint found").
    // `configured_foundry_endpoint` stays the raw `uia.toml` value:
    // `get_foundry_endpoint` applies the same precedence itself on read.
    config.foundry.endpoint = settings::resolve_foundry_endpoint(
        configured_foundry_endpoint.clone(),
        settings::load(&foundry_settings_path),
    );

    let audio_settings_path = audio_settings_path_for(&config_path);
    // The sidecar (UI-set) overrides win over `uia.toml`'s `[audio]`
    // values field-by-field — see `settings::resolve_audio_settings`. Applied
    // to `config.audio` itself, in place, before `build_session` ever reads
    // it below: no second code path through the audio stack for "did the UI
    // override this," just the one `Config` `build_session` already trusted.
    // A persisted device that is not plugged in stays pinned: the backends
    // open it in a waiting state rather than failing the session.
    let configured_audio_settings = config.audio.clone();
    config.audio =
        settings::resolve_audio_settings(&config.audio, settings::load(&audio_settings_path));
    let current_audio_settings = CurrentAudioSettings(Mutex::new(config.audio.clone()));

    let model_settings_path = model_settings_path_for(&config_path);
    // Same restart-to-switch tier as the engine choice (S18) and FD5: all
    // three model fields are baked into `build_session`, so resolving them
    // once here (rather than watching the sidecar live) matches what a
    // restart is required for.
    let persisted_model_settings: Option<settings::ModelSettings> =
        settings::load(&model_settings_path);
    let current_model_settings = CurrentModelSettings {
        openai: settings::resolve_openai_model(
            config.openai.model.clone(),
            persisted_model_settings.as_ref(),
        ),
        bedrock: settings::resolve_bedrock_model(
            config.bedrock.model.clone(),
            persisted_model_settings.as_ref(),
        ),
        foundry: settings::resolve_foundry_model(
            config.foundry.deployment.clone(),
            persisted_model_settings.as_ref(),
        ),
        foundry_transcription: settings::resolve_foundry_transcription_deployment(
            config.foundry.transcription_deployment.clone(),
            persisted_model_settings.as_ref(),
        ),
    };
    config.openai.model = current_model_settings.openai.clone();
    config.bedrock.model = current_model_settings.bedrock.clone();
    config.foundry.deployment = current_model_settings.foundry.clone();
    config.foundry.transcription_deployment = current_model_settings.foundry_transcription.clone();
    let configured_transcription_language = config.transcription.language;
    config.transcription.language = settings::resolve_transcription_language(
        configured_transcription_language,
        persisted_model_settings.as_ref(),
    );

    let ui_settings_path = ui_settings_path_for(&config_path);

    let mcp_registry_path = uia_app::mcp_registry::mcp_registry_path_for(&config_path);
    let mcp_local_servers_dir = uia_app::mcp_registry::mcp_local_servers_dir_for(&config_path);
    // Read once at startup, like the engine choice and every other
    // restart-to-apply setting: installing, enabling or adding a server in
    // Settings affects the next launch, not the running session.
    let mcp_registry = uia_app::mcp_registry::load(&mcp_registry_path);
    // Shared with the session task below, which is the only writer.
    let mcp_health = uia_app::session::McpHealth::default();

    let agent_settings_path = agent_settings_path_for(&config_path);
    // No `uia.toml` counterpart to merge with (like `UiSettings`) — a
    // missing sidecar just means every field defaults (name unset, not
    // always-on-top, close hides to tray).
    let agent_settings: settings::AgentSettings =
        settings::load(&agent_settings_path).unwrap_or_default();
    let always_on_top = agent_settings.always_on_top.unwrap_or(false);
    // Resolved once at startup, same restart-to-switch tier as the engine
    // choice (S18) — a live-toggling close behavior mid-session is not worth
    // the extra state plumbing yet.
    let quit_on_close = agent_settings.quit_on_close.unwrap_or(false);

    // Same sibling-of-uia.toml convention as every other sidecar, so a user
    // who deletes the uia-client folder clears their history with it.
    //
    // `None` when memory is off, which is what `build_session` reads as
    // "keep nothing" -- the General tab's toggle wins over `[memory] backend`
    // when it has been set, and defers to it when it has not.
    let memory_enabled =
        settings::resolve_memory_enabled(config.memory.backend, agent_settings.memory_enabled);
    let memory_path = memory_enabled.then(|| uia_app::memory::FileMemory::path_for(&config_path));
    // FD5: which persona the app launches as is baked into `build_session`,
    // so — same restart-to-switch tier as the engine and model choices — the
    // book is read once here rather than watched live. A `switch_persona`
    // call later in the session changes the running prompt and nothing on
    // disk, so this file is only ever rewritten by the Personas tab.
    let persona_book =
        uia_app::personas::load_personas(&uia_app::personas::personas_path_for(&config_path)).book;
    // Same restart-to-switch tier as persona (S11: previously loaded into
    // `agent_settings` for the tray/UI's own display but never actually
    // reached `build_session`, so the model never knew about it).
    let agent_name = agent_settings.name.clone();
    // Same restart-to-switch tier as `agent_name`: read once here, applied
    // once by `build_session`. Blank-vs-unset is `mcp_targets`'s job, not
    // this call site's — the raw value is passed through untouched.
    let home_location = agent_settings.home_location.clone();

    // Two channels, not one — but unlike before (PLAN.md Stage 7 decision
    // #6), `ui_tx`/`ui_rx` now drive ONLY the window (show/hide/focus), and
    // `session_tx` is used exactly once below, immediately, to start the
    // session at launch. Session activation no longer has anything to do
    // with window visibility: `Session::run()` blocks on exactly one
    // activation before its first `connect()` and never asks again, so
    // gating that on a show/hotkey gesture only bought a coupling nobody
    // wanted once the window became independently movable/minimizable/
    // not-always-on-top.
    let (ui_rx, ui_tx) = activation_desktop::build_activation_channel();
    let (session_activation, session_tx) = ChannelActivation::new();
    let _ = session_tx.try_send(ActivationEvent::Show);

    // Built here rather than inside the session task: `.manage()` happens on
    // the builder below, which runs long before `build_session` resolves.
    let session_control = SessionControl::new();
    // Start muted: speaking to the assistant is a thing the user does, not a
    // thing that begins because the app launched. `SessionControl::new()`
    // stays capture-enabled -- that is a `uia-core` contract its headless
    // consumers rely on -- so this is an app-level product decision made
    // explicitly here rather than a change to what the core defaults to.
    //
    // The HUD needs no change to match: it calls `get_capture_enabled` on
    // mount rather than assuming a default, so the mic button renders Muted
    // and one click starts things.
    //
    // Note the scope. This gates *forwarding*: frames are still captured and
    // still measured for the level meter, so the OS microphone indicator is
    // on, and the engine still connects at launch. Nothing the user says
    // reaches the engine until they unmute, which is the privacy-relevant
    // half; closing the device and deferring the connection are separate,
    // larger changes.
    session_control.set_capture_enabled(false);

    // Note: no `request_disconnect()` here. The app starts *connected* and
    // muted, which are two different gates and only one of them is about
    // privacy.
    //
    // This line used to exist and read "start cold ... this stops it costing
    // you at launch too". That premise was wrong: a realtime session bills per
    // token, and a muted mic forwards no audio, so an open connection with
    // nobody talking is a socket and nothing else. What starting cold actually
    // bought was a handshake in front of the user's first word -- the mic
    // button called `request_connect` and then waited on a connect it had just
    // asked for.
    //
    // The mute gate above is what keeps the launch honest. Nothing the user
    // says reaches the engine until they unmute; connecting early only means
    // the pipe is ready when they do.
    let managed_control = session_control.clone();

    // MCP alerts: every connected server's listener sends into `alert_tx`,
    // and `run_alert_coordinator` (started in `setup`) drains it.
    let live_alerts = Arc::new(LiveAlertSettings::from_registry(&mcp_registry));
    let (alert_tx, alert_rx) = tokio::sync::mpsc::unbounded_channel::<Alert>();
    let (state_feed, state_rx) = SessionStateFeed::new(uia_core::session::State::Idle);
    let typed_turn_seen = Arc::new(AtomicBool::new(false));
    let alert_feeds = uia_app::session::AlertFeeds {
        settings: live_alerts.clone(),
        sink: alert_tx,
    };
    let alert_control = session_control.clone();
    let alert_settings = live_alerts.clone();
    let alert_typed_turn_seen = typed_turn_seen.clone();

    tauri::Builder::default()
        // MUST be first: on Linux and Windows the OS starts a NEW process for a
        // deep link, with the URL in argv. This callback runs in the ALREADY
        // RUNNING instance and is the only way the code reaches the process
        // holding the PKCE verifier. `on_open_url` alone does not fire there.
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            // `handle_cli_arguments` ignores the URL unless it is the SOLE CLI
            // argument -- so adding any CLI flag to this app silently breaks
            // deep links. If a flag is ever added, this is what to revisit.
            for arg in argv.iter().skip(1) {
                if oauth_flow::is_callback_url(arg) {
                    oauth_flow::handle_deep_link(app, arg);
                }
            }
        }))
        .plugin(tauri_plugin_deep_link::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_global_shortcut::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .manage(oauth_flow::DeepLinkListener::default())
        .manage(mcp_registry::PendingOAuthSessions::default())
        .manage(SettingsPath(settings_path))
        .manage(CurrentEngine(engine_choice))
        .manage(ConfiguredEngine(configured_engine))
        .manage(FoundrySettingsPath(foundry_settings_path))
        .manage(ConfiguredFoundryEndpoint(configured_foundry_endpoint))
        .manage(AudioSettingsPath(audio_settings_path))
        .manage(ConfiguredAudioSettings(configured_audio_settings))
        .manage(current_audio_settings)
        .manage(AgentSettingsPath(agent_settings_path))
        .manage(ModelSettingsPath(model_settings_path))
        .manage(ConfiguredTranscriptionLanguage(
            configured_transcription_language,
        ))
        .manage(current_model_settings)
        .manage(UiSettingsPath(ui_settings_path))
        .manage(SessionControlState(managed_control))
        .manage(McpRegistryPath(mcp_registry_path))
        .manage(McpLocalServersDir(mcp_local_servers_dir.clone()))
        .manage(McpHealthState(mcp_health.clone()))
        .manage(ConversationStorePath(memory_path.clone()))
        .manage(UpdaterState::default())
        .manage(LiveAlerts(live_alerts))
        .manage(AlertCards(Mutex::new(CardQueue::default())))
        .manage(TypedTurnSeen(typed_turn_seen))
        .manage(state_feed)
        .invoke_handler(tauri::generate_handler![
            commands::session::set_engine,
            commands::session::get_engine,
            commands::session::get_saved_engine,
            commands::secrets::get_secret_status,
            commands::secrets::set_secret,
            commands::secrets::delete_secret,
            commands::settings::get_foundry_endpoint,
            commands::settings::set_foundry_endpoint,
            commands::audio::get_audio_settings,
            commands::audio::set_audio_settings,
            commands::audio::list_input_devices,
            commands::audio::list_output_devices,
            commands::settings::get_model,
            commands::settings::set_model,
            commands::settings::get_transcription_language,
            commands::settings::set_transcription_language,
            commands::settings::get_ui_settings,
            commands::settings::set_ui_settings,
            commands::settings::get_agent_settings,
            commands::settings::set_agent_settings,
            commands::settings::get_personas,
            commands::settings::save_personas,
            commands::settings::set_persona_avatar,
            commands::settings::get_active_persona_avatar_path,
            commands::settings::get_start_at_login,
            commands::settings::set_start_at_login,
            commands::session::set_capture_enabled,
            commands::session::get_capture_enabled,
            commands::session::set_connection_wanted,
            commands::session::get_connection_wanted,
            commands::session::send_typed_turn,
            commands::session::get_text_turn_support,
            commands::session::get_history,
            commands::mcp_local::list_mcp_local_servers,
            commands::mcp_local::install_mcp_local_server,
            commands::mcp_local::remove_mcp_local_server,
            commands::mcp_local::set_mcp_local_server_enabled,
            commands::mcp_local::describe_mcp_local_server,
            commands::mcp_local::get_mcp_local_server_config,
            commands::mcp_local::set_mcp_local_server_config,
            commands::mcp_local::list_mcp_server_health,
            commands::mcp_remote::list_mcp_remote_servers,
            commands::mcp_remote::preview_mcp_remote_server,
            commands::mcp_remote::add_mcp_remote_server,
            commands::mcp_remote::set_mcp_remote_server_enabled,
            commands::alerts::get_mcp_alerts,
            commands::alerts::set_mcp_alerts,
            commands::alerts::take_pending_alerts,
            commands::alerts::dismiss_alert,
            commands::mcp_remote::remove_mcp_remote_server,
            commands::updates::get_update_status,
            commands::updates::check_for_update,
            commands::updates::install_update,
            commands::window::place_hud_window,
            commands::window::alert_cursor_position
        ])
        .setup(move |app| {
            let handle = app.handle().clone();

            // macOS delivers a deep link through this plugin's own event
            // rather than argv (unlike Linux/Windows, see the
            // `single_instance` comment above): `register()` is
            // `UnsupportedPlatform` there, and a bundled `.app`'s
            // `Info.plist` URL type is what actually invokes this callback,
            // in the same already-running process -- no second instance to
            // forward from.
            {
                use tauri_plugin_deep_link::DeepLinkExt;
                let open_url_handle = handle.clone();
                app.deep_link().on_open_url(move |event| {
                    for url in event.urls() {
                        oauth_flow::handle_deep_link(&open_url_handle, url.as_str());
                    }
                });
            }

            // A restart carries already-persisted avatars forward
            // (`set_persona_avatar` only scopes one for the running session
            // that picked it) — re-admit every persona's here so each one
            // renders on every launch, not just the one where it was chosen.
            let personas_path = uia_app::personas::personas_path_for(&config_path);
            for persona in &uia_app::personas::load_personas(&personas_path)
                .book
                .personas
            {
                let Some(ext) = &persona.avatar_ext else {
                    continue;
                };
                let path = settings::persona_avatar_path_for(&config_path, &persona.id, ext);
                let _ = handle.asset_protocol_scope().allow_file(&path);
            }
            app.manage(PersonasPath(personas_path));

            activation_desktop::register(&handle, DEFAULT_ACCELERATOR, ui_tx.clone())?;

            let show_item = MenuItemBuilder::with_id("show", "Show").build(app)?;
            let hide_item = MenuItemBuilder::with_id("hide", "Hide").build(app)?;
            let settings_item = MenuItemBuilder::with_id("settings", "Settings…").build(app)?;
            let update_item =
                MenuItemBuilder::with_id("check-updates", "Check for updates…").build(app)?;
            let quit_item = MenuItemBuilder::with_id("quit", "Quit").build(app)?;
            let tray_menu = MenuBuilder::new(app)
                .item(&show_item)
                .item(&hide_item)
                .separator()
                .item(&settings_item)
                .item(&update_item)
                .separator()
                .item(&quit_item)
                .build()?;

            let tray_tx = ui_tx.clone();
            let mut tray = TrayIconBuilder::new()
                .menu(&tray_menu)
                .show_menu_on_left_click(true);
            // `TrayIconBuilder` sets no icon on its own - without an explicit
            // `.icon()` call the tray entry is created with no image at all
            // (confirmed against tauri 2.12.2's source: `build()` passes
            // straight through to the underlying `tray_icon` crate with
            // whatever `.icon()` set, no fallback to the app's window icon).
            // Reuse the icon baked in from `icons/icon.png` via
            // `generate_context!()` so the tray matches the taskbar/window
            // icon instead of showing nothing.
            if let Some(icon) = app.default_window_icon() {
                tray = tray.icon(icon.clone());
            }
            tray.on_menu_event(move |app, event| {
                let id = event.id().as_ref();
                if id == "quit" {
                    app.exit(0);
                    return;
                }
                if id == "settings" {
                    // Settings is now an in-window card (PLAN.md Stage 7
                    // decision #2), not a second Tauri window: show/focus the
                    // one `hud` window and let the frontend switch what it
                    // renders in response to the event.
                    if let Some(hud) = app.get_webview_window(HUD_WINDOW) {
                        let _ = hud.show();
                        let _ = hud.set_focus();
                        let _ = hud.emit(OPEN_SETTINGS_EVENT, ());
                    }
                    return;
                }
                if id == "check-updates" {
                    // Opens Settings, where the result is shown: an
                    // "up to date" answer has nowhere else to appear.
                    if let Some(hud) = app.get_webview_window(HUD_WINDOW) {
                        let _ = hud.show();
                        let _ = hud.set_focus();
                        let _ = hud.emit(OPEN_SETTINGS_EVENT, ());
                    }
                    let check_app = app.clone();
                    tauri::async_runtime::spawn(async move {
                        updater::check_now(&check_app, CheckTrigger::Manual).await;
                    });
                    return;
                }
                if let Some(ev) = activation_event_for_menu_id(id) {
                    let _ = tray_tx.try_send(ev);
                }
            })
            .build(app)?;

            // Announce the initial state so a HUD that mounts after this fires
            // still has something to render.
            emit_state(&handle, uia_core::session::State::Idle);
            // Best-effort only, kept for a HUD that happens to already be
            // listening: this can fire before the webview finishes
            // registering its `listen()`, and Tauri does not buffer events
            // for late listeners, so it must never be the only way the HUD
            // learns the engine choice (S21 found exactly that: a restart
            // into Nova rendered "OpenAI" selected because this emit lost
            // the race). `get_engine` is the reliable, request/response path
            // `App.svelte` actually depends on.
            let _ = handle.emit(ENGINE_EVENT, engine_payload(engine_choice));

            // Window lifecycle, decoupled from settings: pin always-on-top
            // from the resolved agent settings, and make a close (native
            // Alt+F4/taskbar-close, or the HUD's own future ✕ button) hide to
            // the tray instead of quitting, unless the user opted into
            // quit-on-close. This is the one place both are wired, so the
            // custom close button (Phase 3) needs no special-case logic of
            // its own — it just calls `window.close()`.
            if let Some(hud) = handle.get_webview_window(HUD_WINDOW) {
                let _ = hud.set_always_on_top(always_on_top);
                let hud_to_hide = hud.clone();
                hud.on_window_event(move |event| {
                    if let tauri::WindowEvent::CloseRequested { api, .. } = event
                        && !quit_on_close
                    {
                        api.prevent_close();
                        let _ = hud_to_hide.hide();
                    }
                });
            }

            tauri::async_runtime::spawn(run_alert_coordinator(
                handle.clone(),
                alert_control,
                alert_settings,
                alert_typed_turn_seen,
                alert_rx,
                state_rx,
            ));

            // Update checks: 30 s after launch, then every 6 h, each one
            // gated on the agent settings' `auto_update_check`.
            updater::spawn_background_checks(handle.clone(), agent_settings_path_for(&config_path));

            // Mirror the connection gate onto the webview. Its own `watch` is
            // the source of truth; this only republishes it, so the UI can
            // never disagree with what the session is actually doing.
            let conn_handle = handle.clone();
            let mut conn_rx = session_control.subscribe_connection_wanted();
            tauri::async_runtime::spawn(async move {
                loop {
                    let wanted = *conn_rx.borrow_and_update();
                    let _ = conn_handle.emit(CONNECTION_EVENT, connection_payload(wanted));
                    if conn_rx.changed().await.is_err() {
                        break;
                    }
                }
            });

            // Drain the UI activation channel: window show/hide/toggle only.
            // The session no longer listens on this channel at all (see the
            // `session_tx.try_send` above, in `main`) — showing or hiding the
            // overlay must never start or stop the voice session.
            let drain_handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let mut ui_rx = ui_rx;
                while let Some(event) = ui_rx.next().await {
                    if let Some(hud) = drain_handle.get_webview_window(HUD_WINDOW) {
                        let _ = apply_to_window(&hud, event);
                    }
                }
            });

            // The session itself.
            let session_handle = handle.clone();
            // Cloned into the task rather than borrowed: the setup closure
            // returns long before the spawned session future resolves.
            let task_registry = mcp_registry.clone();
            let task_local_servers_dir = mcp_local_servers_dir.clone();
            let task_health = mcp_health.clone();
            tauri::async_runtime::spawn(async move {
                let build = build_session(
                    &config,
                    engine_choice,
                    Box::new(session_activation),
                    &store,
                    &persona_book,
                    agent_name.as_deref(),
                    // The same handle the commands hold. `build_session` sets
                    // it on the session itself, and gives the `switch_persona`
                    // tool a clone of it — the two must not diverge.
                    session_control,
                    memory_path.clone(),
                    &task_registry,
                    &task_local_servers_dir,
                    home_location.as_deref(),
                    &task_health,
                    &alert_feeds,
                );
                let mut session = match build.await {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("uia: cannot start a session: {e}");
                        return;
                    }
                };

                // Subscribed BEFORE `run`, or the first transitions are missed.
                let mut states = session.subscribe_state();
                let mut level = session.subscribe_level();
                let mut errors = session.subscribe_error();
                let mut turns = session.subscribe_turn();

                let mut waiting = session.subscribe_audio_waiting();
                let state_handle = session_handle.clone();
                tauri::async_runtime::spawn(async move {
                    // One task for state, errors and device waits so the emits
                    // keep their order: the wait notice shares the error line
                    // and must land after the state change that clears it.
                    // A lagged HUD skips to the newest value rather than
                    // dying. Skipping keeps `notice` in step with the HUD:
                    // both see only what this loop emits, so a skipped
                    // state or error is one neither of them saw. Errors also go to stderr: the terminal is
                    // watched during manual testing (UIA_DUMP_EVENTS lives
                    // there too), and a crashed/never-opened webview must not
                    // be the only place this shows up.
                    use tokio::sync::broadcast::error::RecvError;
                    let mut notice = WaitingNotice::new();
                    let mut waiting_open = true;
                    loop {
                        let message = tokio::select! {
                            state = states.recv() => match state {
                                Ok(s) => {
                                    emit_state(&state_handle, s);
                                    notice.on_state(s)
                                }
                                Err(RecvError::Lagged(_)) => continue,
                                Err(RecvError::Closed) => break,
                            },
                            error = errors.recv() => match error {
                                Ok(msg) => {
                                    eprintln!("uia: engine error: {msg}");
                                    notice.on_error();
                                    let _ = state_handle.emit(ERROR_EVENT, error_payload(&msg));
                                    None
                                }
                                Err(RecvError::Lagged(_)) => continue,
                                Err(RecvError::Closed) => break,
                            },
                            changed = waiting.changed(), if waiting_open => {
                                if changed.is_err() {
                                    waiting_open = false;
                                    continue;
                                }
                                let value = waiting.borrow_and_update().clone();
                                notice.on_waiting(value)
                            }
                        };
                        if let Some(message) = message {
                            let _ = state_handle.emit(ERROR_EVENT, error_payload(&message));
                        }
                    }
                });

                let level_handle = session_handle.clone();
                tauri::async_runtime::spawn(async move {
                    let mut ticker = tokio::time::interval(LEVEL_INTERVAL);
                    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                    loop {
                        ticker.tick().await;
                        let rms = *level.borrow_and_update();
                        let _ = level_handle.emit(LEVEL_EVENT, level_payload(rms));
                    }
                });

                let turn_handle = session_handle.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        match turns.recv().await {
                            Ok(turn) => {
                                let _ =
                                    turn_handle.emit(TURN_EVENT, uia_app::hud::turn_payload(&turn));
                            }
                            // A HUD that fell behind skips to the newest
                            // exchanges rather than dying. It has `get_history`
                            // for the complete record, so dropped events cost
                            // it nothing it cannot recover.
                            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                        }
                    }
                });

                // The capability signal (S0). Subscribed here, next to the
                // other three, but fed by a `watch` rather than a broadcast:
                // this is a state, so a lagging HUD wants the newest value,
                // never a backlog. `publish_text_turn_support` already
                // suppresses no-op sends, so every wake-up here is a real
                // transition — an engine switch, or FD3's degrade.
                let mut support = session.control().subscribe_text_turn_support();
                let support_handle = session_handle.clone();
                tauri::async_runtime::spawn(async move {
                    loop {
                        // Emit the value current at subscription time first,
                        // then only on change: the session publishes its
                        // engine's answer during `set_control`, above, which
                        // has already happened by the time this task runs.
                        let payload =
                            uia_app::hud::text_turn_support_payload(&support.borrow_and_update());
                        let _ = support_handle.emit(TEXT_TURN_SUPPORT_EVENT, payload);
                        if support.changed().await.is_err() {
                            break;
                        }
                    }
                });

                let outcome = session.run().await;
                eprintln!("uia: session ended: {outcome:?}");
            });

            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error building the uia-app Tauri application")
        .run(|_app, _event| {});
}
