#!/usr/bin/env bash
# Source-build the pinned database and extensions. Build products stay outside the source tree.
set -euo pipefail
store="$(cd "$(dirname "$0")" && pwd)"
android="$(dirname "$store")"
repo="$(cd "$android/../../.." && pwd)"
: "${ANDROID_NDK_HOME:?set ANDROID_NDK_HOME}"
cache="${MAILCRAFT_ANDROID_STORE_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/mailcraft-android-store}"
mkdir -p "$cache"
checkout() {
    local path="$1" url="$2" revision="$3"
    if [ ! -d "$path/.git" ]; then git init --quiet "$path"; fi
    if ! git -C "$path" cat-file -e "$revision^{commit}" 2>/dev/null; then git -C "$path" fetch -q --depth=1 "$url" "$revision"; fi
    git -C "$path" archive "$revision"
}
build="$(mktemp -d "$cache/build.XXXXXXXX")"
# Only this invocation owns its temporary sources and objects. The pinned Git cache is reused.
trap 'rm -rf "$build"' EXIT
mkdir "$build/core" "$build/vector"
checkout "$cache/pglite" https://github.com/Midwess/pglite-rs.git 14e9d2cbeeaf0aeb5b75c017046f40fc5b150fff | tar -xf - -C "$build/core"
pg="$build/core/postgres-pglite"
mkdir -p "$pg"
checkout "$cache/postgres" https://github.com/electric-sql/postgres-pglite.git 06c837c6a30335169df786c610ed224bc51d81c0 | tar -xf - -C "$pg"
checkout "$cache/pgvector" https://github.com/pgvector/pgvector.git 35ab919bf5da677709b2ebb8be07480bb25e97cf | tar -xf - -C "$build/vector"
for patch in "$build/core"/native/patches/*.patch; do (cd "$pg" && git apply --no-index "$patch"); done
# Use the portable DSM implementation on Bionic. PostgreSQL's port.h otherwise forces POSIX shm_open on.
cat >"$build/dsm.h" <<'HEADER'
#include "postgres.h"
#undef HAVE_SHM_OPEN
HEADER
echo "dsm_impl.o guc_tables.o: override CFLAGS += -include $build/dsm.h" >"$build/mobile.mk"
native="$build/core/native"
defs="$(sed -n '/^PGLITE_DEFS="/,/^$/p' "$native/build-libpglite.sh" | tr '\n' ' ' | sed -E 's/^PGLITE_DEFS="//; s/" *$//; s/\\ +/ /g')"
prebuilt=("$ANDROID_NDK_HOME"/toolchains/llvm/prebuilt/*/bin)
tools="${prebuilt[0]}"
targets=("$@"); if [ "${#targets[@]}" -eq 0 ]; then targets=(arm64-v8a x86_64); fi
for abi in "${targets[@]}"; do
    case "$abi" in arm64-v8a) arch=aarch64;; x86_64) arch=x86_64;; *) echo "Unsupported Android ABI: $abi" >&2; exit 1;; esac
    b="$build/$abi"; mkdir -p "$b/pg" "$b/artifact" "$b/objects" "$b/vector"
    export CC="$tools/${arch}-linux-android26-clang" AR="$tools/llvm-ar" RANLIB="$tools/llvm-ranlib"
    (cd "$b/pg" && "$pg/configure" --host="$arch-unknown-linux-android" --build="$(sh "$pg/config/config.guess")" --prefix="$b/install" --without-icu --without-readline --without-zlib --disable-nls --without-ldap CFLAGS="-O2 -fPIC" ac_cv_have_decl_preadv=no ac_cv_have_decl_pwritev=no ac_cv_func_posix_fallocate=no)
    "$CC" -O2 -fPIC -include stdlib.h -include stdbool.h -D__key=key -Dexit=pgl_native_exit -c "$pg/pglite/src/pglitec/pglitec.c" -o "$b/objects/pglitec.o"
    for obj in pglite_native pglite_reset pglite_static_ext; do "$CC" -O2 -fPIC -I"$native" -c "$native/$obj.c" -o "$b/objects/$obj.o"; done
    make -C "$b/pg/src/port" pg_config_paths.h
    python3 - "$b/pg/src/port/pg_config_paths.h" <<'PY'
import re, sys
from pathlib import Path
header = Path(sys.argv[1])
data = header.read_text()
for name, path in (("PGSHAREDIR", "share/postgresql"), ("PKGLIBDIR", "lib/postgresql")):
    data, replaced = re.subn(r'^#define '+name+r' ".*?"$', '#define '+name+' "/proc/self/cwd/mailcraft-runtime/'+path+'"', data, flags=re.M)
    if replaced != 1: raise SystemExit("PostgreSQL install path definition changed")
header.write_text(data)
PY
    for target in 'backend generated-headers' 'port all' 'common all' 'backend all'; do
        MAKEFILES="$build/mobile.mk" make -C "$b/pg/src/${target% *}" -j"${JOBS:-4}" "${target#* }" "COPT=$defs" "LDFLAGS_EX=$b/objects/pglitec.o $b/objects/pglite_native.o"
    done
    # Single-user engine and the binary entry use different entry-point names.
    (cd "$b/pg/src/backend/main" && make -W "$pg/src/backend/main/main.c" main.o "COPT=$defs -Dmain=pgl_backend_main")
    (cd "$b/pg" && {
        echo "create $b/artifact/libpglite.a"
        find src/backend src/timezone -name objfiles.txt -exec cat {} + | tr ' ' '\n' | sed '/^$/d' | sort -u | sed 's/^/addmod /'
        echo "addlib src/common/libpgcommon_srv.a"; echo "addlib src/port/libpgport_srv.a"
        for obj in "$b"/objects/*.o; do echo "addmod $obj"; done
        echo save; echo end
    } | "$AR" -M)
    tar -cf "$b/artifact/pglite-runtime.tar" -T /dev/null
    dest="$android/app/src/main/jniLibs/$abi"; mkdir -p "$dest"
    for c in "$build"/vector/src/*.c; do "$CC" -fPIC -O2 -I"$b/pg/src/include" -I"$pg/src/include" -I"$build/vector/src" -c "$c" -o "$b/vector/$(basename "${c%.c}").o"; done
    "$CC" -shared "$b"/vector/*.o -lm -o "$dest/libpgvector.so"
    pl="$b/pg/src/pl/plpgsql/src"
    make -C "$pl" -j"${JOBS:-4}" pl_comp.o pl_exec.o pl_funcs.o pl_gram.o pl_handler.o pl_scanner.o
    "$CC" -shared "$pl"/pl_*.o -lm -o "$dest/libplpgsql.so"
    (cd "$repo" && PGLITE_LIB_DIR="$b/artifact" cargo ndk -t "$abi" -P 26 build --release --locked -p mailcraft-agent-store --features android-helper --bin mailcraft-agent-helper)
    target="${CARGO_TARGET_DIR:-$repo/target}"
    cp "$target/$arch-linux-android/release/mailcraft-agent-helper" "$dest/libmailcraft_agent_store.so"
done
python3 "$store/assets.py" "$pg" "$build/vector" "$android/app/src/main/assets/agent-store"
