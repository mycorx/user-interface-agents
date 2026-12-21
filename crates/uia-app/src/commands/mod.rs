// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! Every `#[tauri::command]`, grouped by what it touches. `main` registers them in one `generate_handler!`.

pub mod alerts;
pub mod audio;
pub mod mcp_local;
pub mod mcp_remote;
pub mod secrets;
pub mod session;
pub mod settings;
pub mod updates;
pub mod window;
