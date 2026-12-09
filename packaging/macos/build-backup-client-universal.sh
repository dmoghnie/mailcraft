#!/usr/bin/env bash
# Build pg_basebackup for Apple silicon and Intel and join them, for the universal release.
# Usage: build-backup-client-universal.sh SOURCE NEW_DIRECTORY
# Leaves NEW_DIRECTORY/pg_basebackup beside PostgreSQL-COPYRIGHT, as package.sh expects of
# MAILCRAFT_BACKUP_CLIENT.
set -euo pipefail
if [[ $# != 2 ]]; then
  echo "usage: $0 postgres-pglite-source new-directory" >&2
  exit 2
fi
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
mkdir "$2"
out=$(cd "$2" && pwd)
for cpu in arm64 x86_64; do
  "$here/build-backup-client.sh" "$1" "$out/build-$cpu" "$cpu"
done
lipo -create -output "$out/pg_basebackup" \
  "$out/build-arm64/src/bin/pg_basebackup/pg_basebackup" \
  "$out/build-x86_64/src/bin/pg_basebackup/pg_basebackup"
for cpu in arm64 x86_64; do
  lipo "$out/pg_basebackup" -verify_arch "$cpu"
done
cp "$out/build-arm64/src/bin/pg_basebackup/PostgreSQL-COPYRIGHT" "$out/"
lipo -info "$out/pg_basebackup"
