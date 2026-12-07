#!/usr/bin/env bash
# Build the optional x64 Windows database helper; the desktop GUI keeps its MSVC toolchain.
set -euo pipefail
: "${PGLITE_LIB_DIR:?directory containing the native x64 MinGW pglite library, runtime and pgvector archives}"
: "${WINDOWS_ZLIB_DLL:?x64 zlib1.dll used by this PostgreSQL build}"
: "${PGLITE_LICENSE:?pglite-rs MIT license}"
: "${POSTGRES_LICENSE:?PostgreSQL COPYRIGHT}"
: "${PGVECTOR_LICENSE:?pgvector LICENSE}"
: "${ZLIB_LICENSE:?zlib LICENSE}"
dest=${1:?output directory}
repo=$(cd "$(dirname "$0")/../.." && pwd)
target=x86_64-pc-windows-gnu
for item in libpglite.a libz.dll.a pglite-runtime.tar.zst "pglite-ext-pgvector-$target.tar.gz"; do
  test -s "$PGLITE_LIB_DIR/$item" || { echo "Missing $item in PGLITE_LIB_DIR" >&2; exit 1; }
done
for notice in "$PGLITE_LICENSE" "$POSTGRES_LICENSE" "$PGVECTOR_LICENSE" "$ZLIB_LICENSE"; do
  test -s "$notice" || { echo 'A required license file is missing' >&2; exit 1; }
done
test -s "$WINDOWS_ZLIB_DLL"
# Windows binds PostgreSQL symbols to a named PE image. A DLL built for postgres.exe
# or for a differently named benchmark cannot use this embedded server.
inspector=${OBJDUMP:-x86_64-w64-mingw32-objdump}
member=$(tar -tzf "$PGLITE_LIB_DIR/pglite-ext-pgvector-$target.tar.gz" | awk '/(^|\/)vector\.dll$/ {print}')
if [[ -z $member || $member == *$'\n'* ]]; then echo 'Expected exactly one pgvector DLL' >&2; exit 1; fi
stage=$(mktemp -d "${TMPDIR:-/tmp}/mailcraft-vector-pe.XXXXXXXX")
trap 'unlink "$stage/vector.dll" 2>/dev/null || true; rmdir "$stage"' EXIT
tar -xOzf "$PGLITE_LIB_DIR/pglite-ext-pgvector-$target.tar.gz" "$member" >"$stage/vector.dll"
imports=$("$inspector" -p "$stage/vector.dll" | awk '/DLL Name:/ {print tolower($3)}')
if ! grep -Fxq 'mailcraft-windows-store.exe' <<<"$imports"; then
  echo 'Rebuild the pgvector DLL against the import library for mailcraft-windows-store.exe.' >&2
  exit 1
fi
member=$(tar -tf "$PGLITE_LIB_DIR/pglite-runtime.tar.zst" | awk '/(^|\/)mailcraft_plpgsql\.dll$/ {print}')
if [[ -z $member || $member == *$'\n'* ]]; then echo 'Expected exactly one PL/pgSQL DLL' >&2; exit 1; fi
tar -xOf "$PGLITE_LIB_DIR/pglite-runtime.tar.zst" "$member" >"$stage/vector.dll"
imports=$("$inspector" -p "$stage/vector.dll" | awk '/DLL Name:/ {print tolower($3)}')
if ! grep -Fxq 'mailcraft-windows-store.exe' <<<"$imports"; then
  echo 'Rebuild the PL/pgSQL DLL against the import library for mailcraft-windows-store.exe.' >&2
  exit 1
fi
(cd "$repo" && cargo build --locked --release --target "$target" -p mailcraft-agent-store --features windows-helper --bin mailcraft-windows-store)
mkdir -p "$dest"
build_dir=${CARGO_TARGET_DIR:-"$repo/target"}
cp "$build_dir/$target/release/mailcraft-windows-store.exe" "$dest/"
cp "$WINDOWS_ZLIB_DLL" "$dest/zlib1.dll"
{
  for label in PGLITE_LICENSE POSTGRES_LICENSE PGVECTOR_LICENSE ZLIB_LICENSE; do
    printf '\n%s\n\n' "$label"
    cat "${!label}"
  done
} >"$dest/AGENT-STORE-LICENSES.txt"
