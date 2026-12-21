// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Tauri commands for remote MCP servers, including the OAuth sign-in flow.

use crate::state::McpRegistryPath;
use tauri::{Emitter, Manager};
use uia_app::mcp_registry;
use uia_app::oauth_flow;
use uia_app::secrets::SecretStore;

/// Emitted when the background OAuth token exchange (`complete_oauth_sign_in`)
/// fails, at any of its three failure points, AFTER the Tauri command that
/// started it has already returned `NeedsAuthorization` to the frontend and
/// moved on — there is no request/response call left to report a failure
/// through. Before this event existed, a keychain failure (or any other
/// exchange error) here left the Settings form stuck on "Waiting for you to
/// finish signing in…" forever (until the 5-minute `OAUTH_BROWSER_TIMEOUT`,
/// for the one failure mode that already had one), with no indication
/// anything had gone wrong — worse than the spec's "plain inline error"
/// requirement, not merely short of it.
pub const OAUTH_SIGN_IN_ERROR_EVENT: &str = "uia://oauth-sign-in-error";

/// `name` lets the frontend ignore an error for a sign-in it isn't currently
/// waiting on (e.g. an abandoned attempt's background task finishing late
/// after the user already started a different one).
pub fn oauth_sign_in_error_payload(name: &str, message: &str) -> serde_json::Value {
    serde_json::json!({ "name": name, "message": message })
}

/// How long the background OAuth-completion task waits for the browser
/// round trip to finish, once `preview_mcp_remote_server` has already
/// returned `NeedsAuthorization` and opened (or handed the frontend) the
/// authorize URL.
///
/// Deliberately its own constant, not `mcp_registry::PREVIEW_TIMEOUT`: that
/// one bounds two machine-to-machine HTTP round trips (a few seconds at
/// most, and a mistyped URL must fail fast). This one bounds a human reading
/// a consent screen and typing a password into it — five seconds would fail
/// nearly every real sign-in.
pub const OAUTH_BROWSER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(300);

/// What the frontend is allowed to see about a remote server.
///
/// `header_value` is deliberately absent and `has_header` stands in for it:
/// the value is a bearer token, and echoing it back into the WebView on
/// every tab open would put it somewhere it never needs to be.
#[derive(serde::Serialize)]
pub struct RemoteServerSummary {
    pub name: String,
    pub url: String,
    pub header_name: Option<String>,
    pub has_header: bool,
    pub enabled: bool,
    pub declared_name: Option<String>,
    pub declared_version: Option<String>,
    pub tools: Vec<mcp_registry::DeclaredTool>,
}

impl From<mcp_registry::RemoteEntry> for RemoteServerSummary {
    fn from(e: mcp_registry::RemoteEntry) -> Self {
        Self {
            name: e.name,
            url: e.url,
            has_header: e.header_value.is_some(),
            header_name: e.header_name,
            enabled: e.enabled,
            declared_name: e.declared_name,
            declared_version: e.declared_version,
            tools: e.tools,
        }
    }
}

#[tauri::command]
pub fn list_mcp_remote_servers(state: tauri::State<McpRegistryPath>) -> Vec<RemoteServerSummary> {
    mcp_registry::load(&state.0)
        .remote_servers
        .into_iter()
        .map(RemoteServerSummary::from)
        .collect()
}

/// What `preview_mcp_remote_server`/`add_mcp_remote_server` hand back to the
/// frontend: either a server that connected, or a browser URL the user must
/// open before either command can succeed. Serialized with a `kind` tag so
/// the frontend can switch on it directly rather than parsing an error
/// string for a URL.
///
/// Wiring the frontend to actually open `authorize_url` and react to the
/// eventual sign-in is Task 8's job — this only guarantees the backend has
/// somewhere honest to put the URL rather than smuggling it through an
/// `Err(String)`.
#[derive(serde::Serialize)]
#[serde(tag = "kind")]
pub enum PreviewOutcome {
    Connected(RemoteServerSummary),
    NeedsAuthorization { authorize_url: String },
}

/// Connect to a remote server and report what it declares itself to be.
/// Persists nothing — this is the review step, and `add_mcp_remote_server`
/// is the decision.
///
/// An `Ok(PreviewOutcome::NeedsAuthorization { .. })` means the server
/// answered 401: `mcp_registry::preview_remote`'s OAuth branch has already
/// stashed the in-flight `AuthorizationSession` in `PendingOAuthSessions`
/// and this command has spawned `complete_oauth_sign_in` to wait for the
/// browser round trip in the background — see that function's doc comment
/// for what happens next. A caller retries this same command once signed in;
/// see `mcp_registry::preview_remote`'s own doc comment for why that retry
/// needs no dedicated "finish" command.
#[tauri::command]
pub async fn preview_mcp_remote_server(
    app: tauri::AppHandle,
    name: String,
    url: String,
    header_name: Option<String>,
    header_value: Option<String>,
    oauth_client_id: Option<String>,
    auth: mcp_registry::RemoteAuth,
) -> Result<PreviewOutcome, String> {
    let name_for_task = name.clone();
    let outcome = {
        let pending_sessions = app.state::<mcp_registry::PendingOAuthSessions>();
        let pending_authorizations = app
            .state::<oauth_flow::DeepLinkListener>()
            .pending_authorizations();
        mcp_registry::preview_remote(
            name,
            url,
            header_name,
            header_value,
            oauth_client_id,
            auth,
            pending_sessions.inner(),
            &pending_authorizations,
        )
        .await
    };
    match outcome {
        Ok(entry) => Ok(PreviewOutcome::Connected(RemoteServerSummary::from(entry))),
        Err(mcp_registry::RegistryError::NeedsAuthorization {
            authorize_url,
            state,
        }) => {
            // A repeat call (the frontend's "check again" button, clicked
            // before the human finishes signing in) resumes the SAME
            // pending session now (`preview_remote`'s dedup, finding 2) --
            // so `state` here may be one `complete_oauth_sign_in` already
            // has a background task waiting on. That function checks for
            // exactly this before spawning a second one.
            complete_oauth_sign_in(app, name_for_task, state);
            Ok(PreviewOutcome::NeedsAuthorization { authorize_url })
        }
        Err(e) => Err(e.to_string()),
    }
}

/// Waits for the browser round trip a `NeedsAuthorization` preview started,
/// then finishes the token exchange — the second half of the two-phase OAuth
/// flow `mcp_registry::preview_remote` begins.
///
/// Runs to completion in the background rather than being awaited by the
/// Tauri command that spawns it: that command has already returned the
/// authorize URL to the frontend, and nothing here has a caller left to
/// report back to (Task 8's frontend work owns notifying the user once this
/// finishes; this function's only job is making sure the credentials
/// actually land in the keychain).
///
/// `session.handle_callback_url` is what persists the exchanged token into
/// the keychain, via the same `KeyringCredentialStore` clone
/// `mcp_registry::preview_remote` wired into the manager before this session
/// was ever built — nothing further needs to be written here for a
/// subsequent `preview_mcp_remote_server`/`add_mcp_remote_server` retry to
/// find it.
///
/// Idempotent per `state`, guarded by `PendingOAuthSessions::should_spawn_
/// task` (finding 2, 2026-08-30 whole-branch review): since a repeat
/// `preview_mcp_remote_server` call now RESUMES an existing pending session
/// rather than minting a fresh one, it also calls this function again with
/// the SAME `state`. Spawning a second background task for that state would
/// register a second `oneshot` waiter under it in `DeepLinkListener`,
/// silently replacing (and thereby cancelling) the first task's wait rather
/// than running alongside it — so every exit path below releases the guard
/// via `finish_task` once it is actually done with `state`, and a call that
/// finds the guard already held returns immediately, doing nothing.
pub fn complete_oauth_sign_in(app: tauri::AppHandle, name: String, state: String) {
    use uia_mcp::callback::CallbackListener;

    if !app
        .state::<mcp_registry::PendingOAuthSessions>()
        .should_spawn_task(&state)
    {
        return;
    }

    tauri::async_runtime::spawn(async move {
        let listener = app.state::<oauth_flow::DeepLinkListener>().inner().clone();
        let callback_url = match tokio::time::timeout(
            OAUTH_BROWSER_TIMEOUT,
            listener.await_callback(&state),
        )
        .await
        {
            Ok(Ok(url)) => url,
            Ok(Err(e)) => {
                eprintln!("uia: OAuth sign-in did not complete: {e}");
                let _ = app.emit(
                    OAUTH_SIGN_IN_ERROR_EVENT,
                    oauth_sign_in_error_payload(&name, &e.to_string()),
                );
                app.state::<mcp_registry::PendingOAuthSessions>()
                    .finish_task(&state);
                return;
            }
            Err(_elapsed) => {
                eprintln!("uia: OAuth sign-in timed out waiting for the browser");
                let _ = app.emit(
                    OAUTH_SIGN_IN_ERROR_EVENT,
                    oauth_sign_in_error_payload(
                        &name,
                        "the sign-in page timed out waiting for you to finish",
                    ),
                );
                app.state::<mcp_registry::PendingOAuthSessions>()
                    .finish_task(&state);
                return;
            }
        };

        let pending_sessions = app.state::<mcp_registry::PendingOAuthSessions>();
        let session = pending_sessions.take(&state);
        pending_sessions.finish_task(&state);
        let Some(session) = session else {
            // Already completed (or timed out and was never retried) by
            // another callback for the same state; nothing left to do.
            eprintln!("uia: OAuth callback arrived for an unknown or already-completed sign-in");
            return;
        };

        if let Err(e) = session.handle_callback_url(&callback_url).await {
            eprintln!("uia: OAuth token exchange failed: {e}");
            let _ = app.emit(
                OAUTH_SIGN_IN_ERROR_EVENT,
                oauth_sign_in_error_payload(&name, &e.to_string()),
            );
        }
    });
}

/// Re-runs the declaration and, only if it succeeds, stores the server —
/// disabled, per `add_remote`.
///
/// The connection is made again rather than trusting a preview the frontend
/// hands back: nothing is cached between the two calls, and a backend that
/// stored whatever the WebView claimed a server had said would make the
/// declaration requirement decorative.
///
/// An OAuth server whose sign-in has not completed yet cannot be added:
/// `preview_remote` returns `NeedsAuthorization` rather than an entry to
/// store, so this returns `PreviewOutcome::NeedsAuthorization` the same way
/// `preview_mcp_remote_server` does — a background task is spawned to finish
/// the token exchange, and the caller retries this same command (with the
/// same `RemoteAuth::OAuth`/`oauth_client_id`) once signed in, which is
/// deliberate per that function's own doc comment: it must not start a
/// second browser flow, and a plain retry finds the credentials the first
/// leg already stored.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn add_mcp_remote_server(
    app: tauri::AppHandle,
    state: tauri::State<'_, McpRegistryPath>,
    name: String,
    url: String,
    header_name: Option<String>,
    header_value: Option<String>,
    oauth_client_id: Option<String>,
    auth: mcp_registry::RemoteAuth,
) -> Result<PreviewOutcome, String> {
    let name_for_task = name.clone();
    let outcome = {
        let pending_sessions = app.state::<mcp_registry::PendingOAuthSessions>();
        let pending_authorizations = app
            .state::<oauth_flow::DeepLinkListener>()
            .pending_authorizations();
        mcp_registry::preview_remote(
            name,
            url,
            header_name,
            header_value,
            oauth_client_id,
            auth,
            pending_sessions.inner(),
            &pending_authorizations,
        )
        .await
    };
    let entry = match outcome {
        Ok(entry) => entry,
        Err(mcp_registry::RegistryError::NeedsAuthorization {
            authorize_url,
            state: oauth_state,
        }) => {
            // See `preview_mcp_remote_server`'s matching comment: a repeat
            // call may resume the same pending session, and
            // `complete_oauth_sign_in` is guarded against spawning twice
            // for it.
            complete_oauth_sign_in(app, name_for_task, oauth_state);
            return Ok(PreviewOutcome::NeedsAuthorization { authorize_url });
        }
        Err(e) => return Err(e.to_string()),
    };

    let mut registry = mcp_registry::load(&state.0);
    // An OAuth entry can reach `Connected` here without ever going through
    // `NeedsAuthorization` — its previously-issued access token can still be
    // valid (the orchestrator verifies the JWT locally, not against
    // Cognito's own revocation state), so a "session expired" reconnect
    // attempt on an already-added, already-enabled name looks identical to a
    // fresh success. The frontend's `sessionExpired`/`reconnectedNoAdd`
    // tracking only ever sees the `NeedsAuthorization`-retry shape of that,
    // so it renders "Confirm & add" here regardless — which would otherwise
    // hit `add_remote`'s unconditional `DuplicateName` refusal on a plain
    // "already signed in" reconnect. Recognized here instead: nothing about
    // an existing OAuth entry needs re-declaring just because its credential
    // was refreshed.
    let already_registered = entry.auth == mcp_registry::RemoteAuth::OAuth
        && registry.remote_servers.iter().any(|r| r.name == entry.name);
    if !already_registered {
        registry
            .add_remote(entry.clone())
            .map_err(|e| e.to_string())?;
        mcp_registry::save(&state.0, &registry).map_err(|e| e.to_string())?;
    }

    Ok(PreviewOutcome::Connected(RemoteServerSummary::from(entry)))
}

#[tauri::command]
pub fn set_mcp_remote_server_enabled(
    state: tauri::State<McpRegistryPath>,
    name: String,
    enabled: bool,
) -> Result<(), String> {
    let mut registry = mcp_registry::load(&state.0);
    registry
        .set_remote_enabled(&name, enabled)
        .map_err(|e| e.to_string())?;
    mcp_registry::save(&state.0, &registry).map_err(|e| e.to_string())
}

#[tauri::command]
/// Adapter over `mcp_registry::remove_remote_and_clear_credentials`. Supplies
/// the real keystore; the logic and its tests live in the lib, which is the
/// only half `cargo test --workspace` can reach.
pub async fn remove_mcp_remote_server(
    state: tauri::State<'_, McpRegistryPath>,
    name: String,
) -> Result<(), String> {
    let secrets: std::sync::Arc<dyn SecretStore> = std::sync::Arc::new(uia_app::secrets::OsKeyring);
    mcp_registry::remove_remote_and_clear_credentials(&state.0, &name, secrets).await
}
