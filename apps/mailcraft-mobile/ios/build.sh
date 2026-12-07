#!/usr/bin/env bash
# MailCraft for iOS: the Rust library for iPhones and the simulator, as one XCFramework the
# Xcode project (project.yml, made with XcodeGen) links. Runs on a Mac with Xcode, after
# `rustup target add aarch64-apple-ios aarch64-apple-ios-sim`.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cd "$here/../../.."
# Use Cargo's configured output path, including an external CARGO_TARGET_DIR.
target_dir="$(cargo metadata --locked --no-deps --format-version 1 | python3 -c 'import json, sys; print(json.load(sys.stdin)["target_directory"])')"
version="$(cargo xtask version)"
export MAILCRAFT_IOS_VERSION="${version%%-*}"
"$here/store/build.sh"
scratch="$(mktemp -d "${TMPDIR:-/tmp}/mailcraft-ios-core.XXXXXXXX")"
trap 'rm -rf "$scratch"' EXIT
xcrun lipo -create "$target_dir/aarch64-apple-ios/release/libmailcraftcore.a" \
    "$target_dir/arm64e-apple-ios/release/libmailcraftcore.a" -output "$scratch/libmailcraftcore.a"
rm -rf "$here/MailCraftCore.xcframework"
xcodebuild -create-xcframework \
    -library "$scratch/libmailcraftcore.a" -headers "$here/MailCraftCore/include" \
    -library "$target_dir/aarch64-apple-ios-sim/release/libmailcraftcore.a" -headers "$here/MailCraftCore/include" \
    -output "$here/MailCraftCore.xcframework"
cd "$here"
xcodegen generate
echo "Open MailCraft.xcodeproj in Xcode, choose a team for signing, and run."
