// Copyright (c) 2026 MycorX. All rights reserved.
// PolyForm Internal Use 1.0.0 OR PolyForm Noncommercial 1.0.0 — see LICENSE.md.

//! The OpenAI Realtime GA wire protocol and credential handling, shared by the
//! engines that speak it (`uia-openai` and `uia-foundry`). Azure's Realtime API
//! uses the same event schema and ephemeral-secret response shape, so one parser
//! serves both and neither engine depends on the other.

pub mod creds;
pub mod protocol;
