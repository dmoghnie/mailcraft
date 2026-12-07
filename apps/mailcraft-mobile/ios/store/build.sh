#!/usr/bin/env bash
# Build PostgreSQL and both dynamically loaded modules from their pinned sources.
set -euo pipefail
ios="$(cd "$(dirname "$0")/.." && pwd)"
repo="$(cd "$ios/../../.." && pwd)"
cache="${MAILCRAFT_IOS_STORE_CACHE:-${TMPDIR:-/tmp}/mailcraft-ios-store}"
mkdir -p "$cache"
work="$(mktemp -d "$cache/build.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT
checkout() {
    local name="$1" url="$2" rev="$3" path="$cache/$1"
    if [ ! -d "$path/.git" ]; then git init -q "$path"; fi
    if ! git -C "$path" cat-file -e "$rev^{commit}" 2>/dev/null; then git -C "$path" fetch --depth=1 -q "$url" "$rev"; fi
    mkdir -p "$work/$name"
    git -C "$path" archive "$rev" | tar -xf - -C "$work/$name"
}
checkout core https://github.com/Midwess/pglite-rs.git 14e9d2cbeeaf0aeb5b75c017046f40fc5b150fff
checkout postgres https://github.com/electric-sql/postgres-pglite.git 06c837c6a30335169df786c610ed224bc51d81c0
checkout vector https://github.com/pgvector/pgvector.git 35ab919bf5da677709b2ebb8be07480bb25e97cf
pg="$work/postgres"
native="$work/core/native"
for patch in "$native"/patches/*.patch; do (cd "$pg" && git apply --no-index "$patch"); done
# Preserve the SDK's unavailable declaration on system(), not on the callback.
cat >"$work/mobile.h" <<'HEADER'
#ifdef system
#undef system
#include <stdlib.h>
int pgl_system(const char *);
#define system pgl_system
#endif
HEADER
defs="$(sed -n '/^PGLITE_DEFS="/,/^$/p' "$native/build-libpglite.sh" | tr '\n' ' ' | sed -E 's/^PGLITE_DEFS="//; s/" *$//; s/\\ +/ /g')"
export CFLAGS="-O2 -fPIC"
for slice in iphoneos iphoneos-arm64e iphonesimulator; do
    sdkname="${slice%%-*}"
    sdk="$(xcrun --sdk "$sdkname" --show-sdk-path)"
    b="$work/$slice"
    triple=arm64-apple-ios26.0
    rust=aarch64-apple-ios
    if [ "$sdkname" = iphonesimulator ]; then triple="$triple-simulator"; rust="$rust-sim"; fi
    cargo_args=(rustc)
    if [ "$slice" = iphoneos-arm64e ]; then
        triple=arm64e-apple-ios26.0
        rust=arm64e-apple-ios
        # Xcode adds arm64e for Enhanced Security. Rust distributes no prebuilt std for it.
        cargo_args=(+"${MAILCRAFT_IOS_ARM64E_TOOLCHAIN:-nightly}" rustc -Zbuild-std=std,panic_abort)
    fi
    clang=("$(xcrun --find clang)" -target "$triple" -isysroot "$sdk")
    export CC="${clang[*]}"
    mkdir -p "$b/pg" "$b/objects" "$b/vector" "$b/artifact"
    (cd "$b/pg" && "$pg/configure" --host=aarch64-apple-darwin --build=arm-apple-darwin --prefix="$b/install" --without-icu --without-readline --without-zlib --disable-nls --without-ldap ac_cv_have_decl_strchrnul=no ac_cv_func_posix_fallocate=no)
    "${clang[@]}" -O2 -fPIC -include stdlib.h -include stdbool.h -D__key=_key -Dexit=pgl_native_exit -c "$pg/pglite/src/pglitec/pglitec.c" -o "$b/objects/pglitec.o"
    for obj in pglite_native pglite_reset pglite_static_ext; do "${clang[@]}" -O2 -fPIC -I"$native" -c "$native/$obj.c" -o "$b/objects/$obj.o"; done
    make -C "$b/pg/src/port" pg_config_paths.h
    python3 "$ios/store/paths.py" "$b/pg/src/port/pg_config_paths.h"
    flags=("PG_SYSROOT=$sdk" "COPT=$defs -include $work/mobile.h" "LDFLAGS_EX=$b/objects/pglitec.o $b/objects/pglite_native.o")
    for build in 'backend generated-headers' 'port all' 'common all' 'backend all'; do make -C "$b/pg/src/${build% *}" -j"${JOBS:-4}" "${build#* }" "${flags[@]}"; done
    (cd "$b/pg/src/backend/main" && make -W "$pg/src/backend/main/main.c" main.o "PG_SYSROOT=$sdk" "COPT=$defs -include $work/mobile.h -Dmain=pgl_backend_main")
    (cd "$b/pg" && find src/backend src/timezone -name objfiles.txt -exec cat {} + | tr ' ' '\n' | sed '/^$/d' | sort -u > "$b/objects.list" &&
        xcrun libtool -static -o "$b/artifact/libpglite.a" -filelist "$b/objects.list" src/common/libpgcommon_srv.a src/port/libpgport_srv.a "$b"/objects/*.o)
    tar -cf "$b/artifact/pglite-runtime.tar" -T /dev/null
    for src in "$work"/vector/src/*.c; do "${clang[@]}" -O2 -fPIC -I"$b/pg/src/include" -I"$pg/src/include" -I"$work/vector/src" -c "$src" -o "$b/vector/$(basename "${src%.c}").o"; done
    # Darwin exports unrelated hash_create and hash_search routines in libSystem.
    # Import the extension executable's explicit PostgreSQL aliases instead.
    pl="$b/pg/src/pl/plpgsql/src"
    make -C "$pl" -j"${JOBS:-4}" pl_comp.o pl_exec.o pl_funcs.o pl_gram.o pl_handler.o pl_scanner.o "CFLAGS_SL_MODULE=-fvisibility=default" "PG_SYSROOT=$sdk" "COPT=-Dhash_create=mailcraft_pg_hash_create -Dhash_search=mailcraft_pg_hash_search"
    for name in MCVector MCPLpgSQL; do
        objects=("$b"/vector/*.o)
        if [ "$name" = MCPLpgSQL ]; then objects=("$pl"/pl_*.o); fi
        fw="$b/$name.framework"
        mkdir -p "$fw"
        "${clang[@]}" -dynamiclib -undefined dynamic_lookup "-Wl,-install_name,@rpath/$name.framework/$name" -o "$fw/$name" "${objects[@]}"
        if ! xcrun nm -gU "$fw/$name" | grep ' _Pg_magic_func$' >/dev/null; then
            echo "$name does not export its PostgreSQL module header" >&2
            exit 1
        fi
        if [ "$name" = MCPLpgSQL ]; then
            imports="$(xcrun dyld_info -imports "$fw/$name")"
            for symbol in hash_create hash_search; do
                if ! grep -q "_mailcraft_pg_$symbol " <<< "$imports"; then
                    echo "PL/pgSQL is missing its PostgreSQL $symbol import" >&2
                    exit 1
                fi
            done
        fi
        python3 "$ios/store/framework.py" "$fw" "$sdkname"
    done
    (cd "$repo" && PGLITE_LIB_DIR="$b/artifact" cargo "${cargo_args[@]}" --locked --release --target "$rust" -p mailcraft-mobile-native --features ios-agent-helper --lib --crate-type staticlib)
done
out="$work/StoreBuild"
mkdir "$out"
for name in MCVector MCPLpgSQL; do
    device="$work/iphoneos/$name.framework"
    xcrun lipo -create "$device/$name" "$work/iphoneos-arm64e/$name.framework/$name" -output "$work/$name-universal"
    mv "$work/$name-universal" "$device/$name"
    xcodebuild -create-xcframework -framework "$device" -framework "$work/iphonesimulator/$name.framework" -output "$out/$name.xcframework"
done
python3 "$ios/../android/store/assets.py" "$pg" "$work/vector" "$work/archives"
python3 "$ios/store/assets.py" "$work/archives" "$out"
mkdir -p "$ios/StoreBuild"
rsync -a --delete "$out/" "$ios/StoreBuild/"
