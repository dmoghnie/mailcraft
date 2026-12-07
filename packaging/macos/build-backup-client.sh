#!/usr/bin/env bash
# Build pg_basebackup from the postgres-pglite checkout used by pglite-rs 0.2.7.
# Usage: build-backup-client.sh SOURCE NEW_BUILD_DIRECTORY
set -euo pipefail
if [[ $# != 2 ]]; then
  echo "usage: $0 postgres-pglite-source new-build-directory" >&2
  exit 2
fi
src=$(cd "$1" && pwd)
if [[ $(git -C "$src" rev-parse HEAD) != 06c837c6a30335169df786c610ed224bc51d81c0 ]]; then
  echo "expected the PostgreSQL 17.5 checkout used by pglite-rs 0.2.7" >&2
  exit 1
fi
mkdir "$2"
cd "$2"
build=$(pwd)
"$src/configure" --without-icu --without-readline --without-zlib --prefix="$build/install"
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
if otool -L "$client" | tail -n +2 | grep -Ev '^[[:space:]]*/usr/lib/libSystem.B.dylib ' ; then
  echo "the backup client has an unexpected runtime dependency" >&2
  exit 1
fi
cp "$src/COPYRIGHT" "$(dirname "$client")/PostgreSQL-COPYRIGHT"
"$client" --version
