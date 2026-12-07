#!/usr/bin/env bash
# Exercise the runtime embedded in the staged app with a fresh cache and an unprivileged user.
set -euo pipefail
app=$1
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
if [[ $(id -u) == 0 ]]; then
  # Container packaging often runs as root. PostgreSQL runs under an ordinary account.
  install -m755 "$app" "$work/mailcraft"
  mkdir "$work/temp"
  chown nobody "$work/temp"
  chmod 711 "$work"
  runuser -u nobody -- env -u PGLITE_RUNTIME_DIR TMPDIR="$work/temp" "$work/mailcraft" --extract-agent-store-runtime
else
  env -u PGLITE_RUNTIME_DIR TMPDIR="$work" "$app" --extract-agent-store-runtime
fi
