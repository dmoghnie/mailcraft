#!/usr/bin/env bash
# Called by the macOS packager after it defines sign(). Only accept the verified source build.
bundle_cef() {
  local src="$MAILCRAFT_CEF_BUILD_ROOT/chromium/src" cpu out deps runtime
  case "$ARCH" in aarch64) cpu=arm64 ;; x86_64) cpu=x64 ;; *) echo "A CEF build must match the requested Mac architecture." >&2; return 1 ;; esac
  out="out/Release_GN_$cpu"
  deps="$WORK/cef-dependencies.txt"
  (cd "$src" && ./buildtools/mac/gn desc "$out" //cef:cef_framework deps --all) > "$deps"
  [ -s "$deps" ] || return 1
  if grep -E '//(third_party/ffmpeg|media/ffmpeg)([/:]|$)' "$deps"; then
    echo "Refusing to bundle a CEF framework with FFmpeg dependencies." >&2; return 1
  fi
  runtime="$APP/Contents/Helpers/cefclient.app"
  mkdir -p "$APP/Contents/Helpers" "$APP/Contents/Resources/cef"
  ditto "$src/$out/cefclient.app" "$runtime"
  mv "$runtime/Contents/MacOS/cefclient" "$runtime/Contents/MacOS/cefclient-runtime"
  # CEF derives its sandboxed renderer/GPU process paths from the actual process
  # executable basename. Keep these bundles and executables in step with that basename.
  local helper previous next
  for helper in "$runtime/Contents/Frameworks"/"cefclient Helper"*.app; do
    previous=$(basename "$helper" .app)
    next="cefclient-runtime${previous#cefclient}"
    mv "$helper/Contents/MacOS/$previous" "$helper/Contents/MacOS/$next"
    /usr/libexec/PlistBuddy -c "Set :CFBundleExecutable $next" "$helper/Contents/Info.plist"
    mv "$helper" "$runtime/Contents/Frameworks/$next.app"
  done
  rustc --edition 2024 --target "${TARGETS[0]}" -C opt-level=s -C strip=symbols \
    "$ROOT/packaging/cef/launcher-macos.rs" -o "$runtime/Contents/MacOS/cefclient"
  /usr/libexec/PlistBuddy -c "Add :LSUIElement bool true" "$runtime/Contents/Info.plist"
  cp "$src/cef/LICENSE.txt" "$APP/Contents/Resources/cef/CEF-LICENSE.txt"
  cp "$src/LICENSE" "$APP/Contents/Resources/cef/Chromium-LICENSE.txt"
  lipo "$runtime/Contents/MacOS/cefclient" -verify_arch "${cpu/x64/x86_64}"
}

sign_cef() {
  local runtime="$APP/Contents/Helpers/cefclient.app" frameworks framework dylib helper
  # Ad-hoc binaries have no Team ID for macOS library validation; a locally signed
  # CEF executable cannot load its own ad-hoc framework with the hardened flag.
  local options=runtime
  [ "${IDENTITY:--}" != "-" ] || options=0
  frameworks="$runtime/Contents/Frameworks"
  framework="$frameworks/Chromium Embedded Framework.framework"
  for dylib in "$framework"/Versions/A/Libraries/*.dylib; do sign --options "$options" "$dylib"; done
  sign --options "$options" "$framework"
  for helper in "$frameworks"/*.app; do
    case "$helper" in
      *' (Renderer).app') sign --options "$options" --entitlements "$ROOT/packaging/cef/renderer-macos.plist" "$helper" ;;
      *) sign --options "$options" "$helper" ;;
    esac
  done
  sign --options "$options" "$runtime/Contents/MacOS/cefclient-runtime"
  sign --options "$options" "$runtime"
  codesign --verify --deep --strict "$runtime"
}
