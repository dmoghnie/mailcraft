#!/usr/bin/env bash
# Build pg_basebackup from the postgres-pglite checkout used by pglite-rs 0.2.7.
# Usage: build-backup-client.sh SOURCE NEW_BUILD_DIRECTORY [arm64|x86_64]
# The architecture defaults to this Mac's. Another one is cross-compiled; its --version check
# runs under Rosetta for an Intel build on Apple silicon, and is skipped otherwise.
set -euo pipefail
if [[ $# != 2 && $# != 3 ]]; then
  echo "usage: $0 postgres-pglite-source new-build-directory [arm64|x86_64]" >&2
  exit 2
fi
native=$(uname -m)
cpu=${3:-$native}
case "$cpu" in
  arm64) triple=aarch64-apple-darwin ;;
  x86_64) triple=x86_64-apple-darwin ;;
  *) echo "unknown architecture $cpu (arm64 or x86_64)" >&2; exit 2 ;;
esac
src=$(cd "$1" && pwd)
if [[ $(git -C "$src" rev-parse HEAD) != 06c837c6a30335169df786c610ed224bc51d81c0 ]]; then
  echo "expected the PostgreSQL 17.5 checkout used by pglite-rs 0.2.7" >&2
  exit 1
fi
# The oldest macOS MailCraft runs on (LSMinimumSystemVersion in Info.plist.in).
export MACOSX_DEPLOYMENT_TARGET=${MACOSX_DEPLOYMENT_TARGET:-11.0}
mkdir "$2"
cd "$2"
build=$(pwd)
cross=()
if [[ $cpu != "$native" ]]; then
  # The checkout's config.guess isn't executable.
  cross=(--build="$(sh "$src/config/config.guess")" --host="$triple")
fi
# -arch in CC reaches compiling and linking alike, and keeps configure's default CFLAGS.
"$src/configure" ${cross[@]+"${cross[@]}"} CC="cc -arch $cpu" \
  --without-icu --without-readline --without-zlib --prefix="$build/install"
make -C src/backend generated-headers
# These subdirectories share archive prerequisites. Build each one before its consumers.
for component in port common interfaces/libpq fe_utils; do
  make -j4 -C "src/$component" all
done
# postgres-pglite uses private names for the two encoding routines in its static library.
libs="$build/src/interfaces/libpq/libpq.a $build/src/common/libpgcommon.a $build/src/port/libpgport.a"
aliases="-Wl,-alias,_pg_char_to_encoding_private,_pg_char_to_encoding -Wl,-alias,_pg_encoding_to_char_private,_pg_encoding_to_char"
make -C src/bin/pg_basebackup pg_basebackup "libpq_pgport=$libs $aliases"
client=src/bin/pg_basebackup/pg_basebackup
lipo "$client" -verify_arch "$cpu"
if otool -L "$client" | tail -n +2 | grep -Ev '^[[:space:]]*/usr/lib/libSystem.B.dylib ' ; then
  echo "the backup client has an unexpected runtime dependency" >&2
  exit 1
fi
cp "$src/COPYRIGHT" "$(dirname "$client")/PostgreSQL-COPYRIGHT"
if [[ $cpu == "$native" ]]; then
  "$client" --version
elif [[ $cpu == x86_64 ]] && arch -x86_64 /usr/bin/true 2>/dev/null; then
  arch -x86_64 "$client" --version
else
  echo "skipping the $cpu client's --version: this Mac can't run it" >&2
fi
