<!--
Every section below is required; the `release-check` status fails without them.
Comments like this one are stripped, so an untouched section counts as empty.
Also add exactly one `semver:uia-app:<patch|minor|major|none>` label.
-->

## Summary

<!-- What changed and why, in a few sentences. -->

## Release note

<!-- One sentence a user would understand, for the release notes. Write N/A
only if the label is semver:uia-app:none. -->

## Testing

<!-- How you verified it: automated tests, manual steps, or N/A for docs. -->

## Notes for reviewers (optional)

<!-- Where to start, review order for larger PRs, and what feedback you want. -->

## Rules bent (optional)

<!-- Any SOLID/DRY/TDD/YAGNI principle bent on purpose, and why. Delete if none. -->

## Checklist

- [ ] Failing test written first (n/a for docs-only)
- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` and `cargo test --workspace` pass (plus `pnpm run check` and `pnpm run test:e2e` if `src/` changed)
- [ ] `NOTICE.txt` regenerated if a dependency changed
- [ ] Audio, HUD or Tauri changes: walked through the matching checklist in `docs/`, or said here that they were not
- [ ] Exactly one `semver:uia-app:*` label added
