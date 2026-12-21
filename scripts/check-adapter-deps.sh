#!/usr/bin/env bash
# Engine adapters (uia-openai, uia-nova, uia-foundry) implement the ports in
# uia-core and must not depend on each other: a shared wire format belongs in a
# shared crate (uia-realtime for the OpenAI Realtime protocol), not in whichever
# adapter happened to be written first. Otherwise a change to one provider
# silently changes another.
set -euo pipefail

ADAPTERS=(uia-openai uia-nova uia-foundry)
failed=0

for adapter in "${ADAPTERS[@]}"; do
  manifest="crates/${adapter}/Cargo.toml"
  if [[ ! -f "$manifest" ]]; then
    echo "FAIL: $manifest not found"
    exit 1
  fi
  for other in "${ADAPTERS[@]}"; do
    [[ "$other" == "$adapter" ]] && continue
    if grep -nE "^\s*${other}\s*=" "$manifest"; then
      echo "FAIL: ${adapter} depends on ${other}. Move the shared code into uia-core, uia-engine-contract or uia-realtime and depend on that instead."
      failed=1
    fi
  done
done

if [[ "$failed" -ne 0 ]]; then
  exit 1
fi
echo "OK: no engine adapter depends on another"
