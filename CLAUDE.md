# CLAUDE.md

How to write code in this repository: a Rust workspace (edition 2024) behind a Tauri 2 + Svelte 5 desktop app, managed with pnpm. The [README](README.md) has the product overview, [CONTRIBUTING.md](CONTRIBUTING.md) the licence and CLA rules, and [docs/RELEASE.md](docs/RELEASE.md) the release process; this file is the short, mandatory version. It follows the conventions of the sibling `hive` and `mycorx-site` repos.

This file is the single source of agent instructions. `AGENTS.md` only points here, so contributors using other tools get the same rules.

## Test-driven development (TDD)

- Write the failing test first, run it, and watch it fail for the right reason. Then write the minimum code to pass, then refactor with the tests green. A bug fix starts with a test that reproduces the bug.
- One-line tactical edits (a version, a string constant) don't need the full ceremony. When in doubt, do the ceremony.
- Rust tests live next to the code (`#[cfg(test)]`) and in each crate's `tests/`. The release and CLA scripts are tested under `scripts/tests/`. Nothing calls a real provider (OpenAI, Bedrock, Azure AI Foundry) or a real MCP server, and no test needs an audio device: inject the engine, transport and audio port, and use fakes. CI runs on machines with no sound card.
- The Svelte UI is covered by Playwright smoke tests in `e2e/`, which run the built pages in Chromium with Tauri's IPC mocked (`e2e/tauri-mock.ts`; nothing real is called). They prove the UI, not the Rust backend or the real WebView. `pnpm run check` (svelte-check) is the type gate. Keep logic in Rust where it can be unit-tested, and add an e2e test when you change what a card shows or does.

## SOLID, DRY and YAGNI

- One crate or module has one job. `uia-core` holds ports, the conversation state machine and audio primitives, and must stay free of I/O and platform crates (`scripts/check-core-deps.sh` enforces it). Adapters (`uia-audio`, `uia-openai`, `uia-nova`, `uia-foundry`, `uia-mcp`) implement those ports; `uia-app` wires them. The engine adapters never depend on each other (`scripts/check-adapter-deps.sh`): shared code goes in `uia-core`, `uia-engine-contract` or `uia-realtime` (the OpenAI Realtime protocol that `uia-openai` and `uia-foundry` both speak).
- Prefer optional arguments and new methods over changing existing signatures. Inject collaborators rather than building them inside.
- Extract a helper the second time the same logic appears. Search the workspace before writing anything new.
- Cut speculative features. If you deliberately bend a principle, say so in the PR description.

## Dependencies, tools and APIs

- Use the latest stable release of every crate, npm package, tool and GitHub Action. Check the registry before adding or touching one; never pin from memory, never beta, RC or preview. Renovate runs here, so keep its PRs flowing.
- Never use a deprecated API. Treat deprecation warnings (rustc, clippy, Svelte, Vite, TypeScript) as defects.
- Use `pnpm`, never `npm` or `npx`. The version is pinned once in `packageManager` in `package.json`. Node is Node 26, set in `.node-version` (CI reads it with `setup-node`) and `engines` in `package.json`; `scripts/build-macos-package.sh` downloads its own pinned 26.x, so move it along with the others. CI installs with `pnpm install --frozen-lockfile`, so commit `pnpm-lock.yaml` with any dependency change.
- A change to `Cargo.toml`, `Cargo.lock` or `package.json` regenerates `NOTICE.txt` in the same PR (`./scripts/gen-notice.sh`). See CONTRIBUTING.md for the merge rules.
- Every `.rs` and `.ts` file carries the two-line MycorX copyright header; `./scripts/check-copyright-headers.sh --fix` adds it.

## Security

- No secrets in code, tests, logs or git. Provider keys are read from `*.key` files or the environment, and `uia.toml` is per-machine and untracked; both are gitignored, so never `git add -f` them. `uia.example.toml` is the tracked template.
- MCP servers are added only through the validated paths: a self-contained `.mcpb` bundle, or a remote HTTP(S) server that completes the `initialize` handshake. A new remote server starts disabled. Never add a bare-command or unvalidated-URL route, and never loosen the self-contained rule (see [docs/MCP.md](docs/MCP.md)).
- Rust emits IPC events by named const and Svelte listens by string literal; nothing but `scripts/check-ipc-event-names.sh` links the two. Rename both halves together.
- Each desktop OS gets its own native echo cancellation by default and Linux gets none (`scripts/check-os-aec-defaults.sh`). Don't change the platform defaults without updating that check.
- Don't edit `.github/workflows/`, `.github/release-components.json` or `scripts/release/` without a clear reason: they judge every PR, and they are code-owned for that reason.

## Make rules enforceable and verifiable

Prefer, in this order: an API that makes the mistake hard to write, a lint rule or type check, a test, a script under `scripts/check-*.sh`, runtime verification, and only last a written rule here. When the same mistake comes up twice, add a check instead of a sentence, and make its failure message name the fix. Keep comments to the why, never the what. Don't create unsolicited Markdown files.

A WSL2 sandbox has no audio device or display. Say so when a change to audio, the HUD or the Tauri shell was only compiled and unit-tested, and point at the matching checklist in `docs/` instead of claiming it works.

## Token efficiency

- Search first, then read only the relevant lines. Don't re-read a file you just edited.
- Scope test runs while iterating (`cargo test -p <crate> <name>`); run the full set once at the end.
- Keep command output small with quiet flags, `tail` or `head`.
- Reply short: lead with the result and what changed.

## Workflow

- Commit and push as `exp4bra1n` (never a personal address), using Conventional Commits (`feat:`, `fix:`, `docs:`, `chore:`). Work on a branch in an isolated git worktree under `.worktrees/` and open a PR; don't commit straight to `main`. Never push to `main`.
- Use the `gh` CLI for GitHub operations, not the GitHub MCP server.
- PR descriptions follow `.github/pull_request_template.md` and stay short. Keep its headings exactly: `## Summary`, `## Release note` and `## Testing` are enforced by `release-check`, which fails if any is empty. Write `N/A` under Release note only when the label is `none`.
- Start the PR title with a Conventional Commit type (`feat:`, `fix(hud):`, `docs:`, `chore(deps):`). A squash merge uses it as the commit message, and `release-check` fails without it. Renovate and Aikido's autofix are exempt.
- Add exactly one `semver:uia-app:<patch|minor|major|none>` label. `none` is only valid when no app code changed (see `.github/release-components.json`).
- Never edit `version.json` or the version in `tauri.conf.json`, `Cargo.toml` or `Cargo.lock` by hand. The release bot syncs them; to do it locally run `python3 scripts/release bump --help`. The release process and setup are in `docs/RELEASE.md`.
- Specs and plans live under `docs/superpowers/` and are written only when asked.
- Prefer the `.yaml` extension over `.yml` where the tool supports it (GitHub `ISSUE_TEMPLATE` forms are the exception).

## Commands

```bash
pnpm install --frozen-lockfile
pnpm run tauri dev                                  # desktop app (needs uia.toml; not in WSL2)
pnpm run check                                      # svelte-check
pnpm run test:e2e                                   # Playwright UI smoke tests (builds first)
pnpm build                                          # Vite build into dist/
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --workspace
cargo test -p uia-core <name>                       # scope to one crate or test
cargo clippy -p uia-app --features desktop --all-targets -- -D warnings   # needs pnpm build first
./scripts/check-core-deps.sh && ./scripts/check-adapter-deps.sh && ./scripts/check-ipc-event-names.sh && ./scripts/check-copyright-headers.sh && ./scripts/check-os-aec-defaults.sh
./scripts/tests/release/run-release-tests.sh        # release tooling
./scripts/gen-notice.sh --check                     # NOTICE.txt covers every dependency
```
