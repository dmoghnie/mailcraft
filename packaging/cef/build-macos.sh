#!/usr/bin/env bash
# Produce MailCraft's native macOS CEF distribution from a dedicated CEF build directory.
set -euo pipefail

usage() { echo "Usage: $0 BUILD_DIRECTORY [arm64|x64]"; }
if [[ ${1:-} == --help ]]; then usage; exit 0; fi
if [[ $# -lt 1 || $# -gt 2 ]]; then usage >&2; exit 2; fi
if [[ $(uname -s) != Darwin ]]; then echo "This build targets macOS." >&2; exit 2; fi
arch=${2:-$(uname -m)}
case "$arch" in
  arm64) arch_flag=--arm64-build ;;
  x64|x86_64) arch=x64; arch_flag=--x64-build ;;
  *) usage >&2; exit 2 ;;
esac

# ANGLE compiles Metal shaders for both supported macOS architectures.
if ! xcrun metal --version >/dev/null; then
  echo "Install the shader compiler with xcodebuild -downloadComponent MetalToolchain." >&2
  exit 1
fi

cef_rev=69a489b1dd77e5af1f2523665120b4f882cd39d6
mkdir -p "$1"
build_root=$(cd "$1" && pwd -P)
driver="$build_root/automate-$cef_rev.py"
curl --fail --silent --show-error --location \
  "https://raw.githubusercontent.com/chromiumembedded/cef/$cef_rev/tools/automate/automate-git.py" -o "$driver"
echo "94d3ddd1e0d35482132f45dc101a593c9371b6eb2d8ff4af6cfe2734d2e48c6a  $driver" | shasum -a 256 -c -

export GN_DEFINES="is_official_build=true media_use_ffmpeg=false proprietary_codecs=false"
python3 "$driver" --download-dir="$build_root" --branch=8078 --checkout="$cef_rev" "$arch_flag" \
  --with-pgo-profiles --no-debug-build --force-build --no-distrib

src="$build_root/chromium/src"
out="out/Release_GN_$arch"
cd "$src"
deps="$build_root/framework-$arch-dependencies.txt"
./buildtools/mac/gn desc "$out" //cef:cef_framework deps --all > "$deps"
if [[ ! -s "$deps" ]]; then echo "CEF dependency list is empty." >&2; exit 1; fi
if grep -E '//(third_party/ffmpeg|media/ffmpeg)([/:]|$)' "$deps"; then
  echo "CEF still depends on FFmpeg. Distribution stopped." >&2
  exit 1
fi
python3 cef/tools/make_distrib.py --ninja-build --minimal "$arch_flag" --output-dir="$build_root/distribution"
