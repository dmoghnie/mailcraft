#!/usr/bin/env bash
# Build pglite-rs 0.2.7 for the Linux release target. Its published Linux helper requires
# glibc 2.38; the release supports 2.35. Its pgvector may also use the build CPU's instructions.
set -euo pipefail
if [[ $# != 2 ]]; then
  echo "usage: build-agent-store.sh BUILD_DIRECTORY TARGET_TRIPLE" >&2
  exit 2
fi
target=$2
case "$(uname -m):$target" in
  aarch64:aarch64-unknown-linux-gnu) baseline=-march=armv8-a ;;
  x86_64:x86_64-unknown-linux-gnu) baseline=-march=x86-64 ;;
  riscv64:riscv64gc-unknown-linux-gnu) baseline=-march=rv64gc ;;
  *:riscv64gc-unknown-linux-gnu) baseline=-march=rv64gc; cross=true ;;
  *) echo "unsupported build target $target" >&2; exit 1 ;;
esac
mkdir -p "$1"
build=$(cd "$1" && pwd)
work=$(mktemp -d "$build/build.XXXXXX")
trap 'rm -rf "$work"' EXIT

unpack() {
  local name=$1 repo=$2 rev=$3 checksum=$4 dest=$5
  local archive
  if [[ -n ${MAILCRAFT_STORE_SOURCES:-} ]]; then
    archive="$MAILCRAFT_STORE_SOURCES/$name.tar.gz"
  else
    archive="$work/$name.tar.gz"
    curl --proto '=https' --fail --location --silent --show-error --retry 3 \
      "https://codeload.github.com/$repo/tar.gz/$rev" -o "$archive"
  fi
  printf '%s  %s\n' "$checksum" "$archive" | sha256sum -c - >&2
  mkdir -p "$dest"
  tar -xf "$archive" --strip-components=1 -C "$dest"
}
checkout="$work/pglite"
unpack pglite Midwess/pglite-rs 14e9d2cbeeaf0aeb5b75c017046f40fc5b150fff 63815141aace0ee18ed05c410d6d40055f6d2993976ff4c858f5f9a0abdd47e1 "$checkout"
unpack postgres electric-sql/postgres-pglite 06c837c6a30335169df786c610ed224bc51d81c0 af64ffc8a49a68230eb7b716e7869cd311b7aed3126081f411ee3ffeabeb8e99 "$checkout/postgres-pglite"
unpack vector pgvector/pgvector 35ab919bf5da677709b2ebb8be07480bb25e97cf 29fe56df23b41ff4375ae3db2c450199bfc37f59fce9c445fca4e9df6e8d334a "$work/vector"

# Apply upstream's pinned native patches in this checkout, independently of the caller's repository.
git -C "$checkout/postgres-pglite" init -q
out="$checkout/native/out"
prefix="$out/install"
pgconfig="$prefix/bin/pg_config"
if [[ ${cross:-} == true ]]; then
  # The RISC-V release already supplies this cross compiler and emulator. Host tools
  # compile the target objects; QEMU runs the target pg_config used by pgvector.
  tools=${CROSS_COMPILE:-riscv64-linux-gnu-}
  export CC="${tools}gcc" AR="${tools}ar" RANLIB="${tools}ranlib"
  export QEMU_LD_PREFIX="${QEMU_LD_PREFIX:-/usr/riscv64-linux-gnu}"
  emulator=${EMULATOR:-qemu-riscv64}
  mkdir -p "$out/build" "$work/bin"
  # Upstream builds the static archive with the command named ar.
  ln -s "$(command -v "$AR")" "$work/bin/ar"
  export PATH="$work/bin:$PATH"
  (cd "$out/build" && "$checkout/postgres-pglite/configure" --prefix="$prefix" \
    --build="$(cc -dumpmachine)" --host="$("$CC" -dumpmachine)" --with-system-tzdata=/usr/share/zoneinfo \
    --without-icu --without-readline --without-zlib CFLAGS="-O2 -fPIC" LDFLAGS="-Wl,--export-dynamic")
  (cd "$checkout" && GITHUB_ACTIONS=true ./native/build-libpglite.sh)
  for bin in bin/initdb bin/postgres lib/postgresql/libpqwalreceiver.so; do
    # The loader expands ORIGIN after the runtime moves to the user’s cache.
    # shellcheck disable=SC2016
    patchelf --set-rpath '$ORIGIN/../lib:$ORIGIN/..' "$prefix/$bin"
  done
  (cd "$prefix" && tar --exclude lib/postgresql/pgxs -cf "$out/pglite-runtime.tar" share/postgresql lib/postgresql bin/initdb bin/postgres lib/libpq.so*)
  "$emulator" "$prefix/bin/initdb" --version
  pgconfig="$work/bin/target-pg-config"
  printf '#!/bin/sh\nexec "%s" "%s" "$@"\n' "$emulator" "$prefix/bin/pg_config" > "$pgconfig"
  chmod +x "$pgconfig"
else
  export CC="${CC:-cc}"
  (cd "$checkout" && GITHUB_ACTIONS=true ./native/build-libpglite.sh && ./native/relocate-runtime.sh native/out)
fi
make -C "$work/vector" -j"$(nproc)" OPTFLAGS="$baseline" PG_CONFIG="$pgconfig"
make -C "$work/vector" OPTFLAGS="$baseline" PG_CONFIG="$pgconfig" DESTDIR="$work/ext" install
tar -czf "$out/pglite-ext-pgvector-$target.tar.gz" -C "$work/ext$prefix" .
mkdir -p "$build/lib"
cp "$out/libpglite.a" "$out/pglite-runtime.tar" "$out/pglite-ext-pgvector-$target.tar.gz" "$build/lib/"
