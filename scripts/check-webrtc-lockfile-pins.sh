#!/usr/bin/env bash
# `webrtc` and `rtc` are pinned `=X` in crates/uia-openai/Cargo.toml and
# crates/uia-foundry/Cargo.toml. The family is pinned exactly because S9
# shipped a live-only ICE-gathering regression in `webrtc` 0.20.3 that no
# offline test caught, so every bump needs a live voice-session check before
# its pins land. The family is `webrtc`, `rtc` and every `rtc-*` crate beneath
# it (rtc-media, rtc-ice, rtc-sctp, ...): Cargo gives us no way to pin the
# transitive ones, so the committed lockfile alone holds them, and a stray
# `cargo update` moves all but the pinned two. This script fails loudly if ANY
# member differs from the version in the manifests, not just the pinned ones;
# an earlier version checked three crates and let thirteen drift.
set -euo pipefail

LOCKFILE="Cargo.lock"
MANIFESTS=(crates/uia-openai/Cargo.toml crates/uia-foundry/Cargo.toml)

# A missing file must fail loudly rather than read as "nothing drifted" —
# same reasoning as check-core-deps.sh's missing-manifest guard.
for f in "$LOCKFILE" "${MANIFESTS[@]}"; do
  if [[ ! -f "$f" ]]; then
    echo "FAIL: $f not found"
    exit 1
  fi
done

# The single source of truth: the exact pin in the manifests. They must agree.
pinned_version() {
  local manifest="$1" crate="$2" v
  v=$(sed -nE "s/^${crate} = \"=([0-9][^\"]*)\".*/\1/p" "$manifest" | head -n1)
  if [[ -z "$v" ]]; then
    echo "FAIL: ${manifest} has no exact '${crate} = \"=X\"' pin"
    exit 1
  fi
  echo "$v"
}

expected=$(pinned_version "${MANIFESTS[0]}" webrtc)
for manifest in "${MANIFESTS[@]}"; do
  for crate in webrtc rtc; do
    got=$(pinned_version "$manifest" "$crate")
    if [[ "$got" != "$expected" ]]; then
      echo "FAIL: ${manifest} pins ${crate} =${got}, but the family is pinned =${expected} elsewhere. Pin them all to one version."
      exit 1
    fi
  done
done

# `tr -d '\r'` because this repo is developed on Windows with
# core.autocrlf=true, which leaves Cargo.lock CRLF in the working tree. Without
# it the `$` anchors never match locally and the script passes vacuously.
#
# Fed via process substitution, not a `tr | awk` pipe, so `pipefail` cannot turn
# an early `exit` in awk into a spurious SIGPIPE failure.
family=$(awk '
  /^name = / { gsub(/^name = "|"$/, ""); name = $0; next }
  /^version = / && name != "" {
    gsub(/^version = "|"$/, "")
    if (name == "webrtc" || name == "rtc" || name ~ /^rtc-/) print name " " $0
    name = ""
  }
' < <(tr -d '\r' <"$LOCKFILE"))

for required in webrtc rtc rtc-media; do
  if ! grep -qx "${required} .*" <<<"$family"; then
    echo "FAIL: crate '${required}' not found in $LOCKFILE"
    exit 1
  fi
done

drifted=$(awk -v want="$expected" '$2 != want { print "  " $1 " is locked at " $2 }' <<<"$family")
if [[ -n "$drifted" ]]; then
  echo "FAIL: these family crates are not at ${expected}, the version verified live:"
  echo "$drifted"
  echo "Restore them: cargo update -p <crate> --precise ${expected} (or bump every pin together after a live voice-session check)."
  exit 1
fi
echo "OK: all $(wc -l <<<"$family") webrtc/rtc crates are locked at ${expected}"
