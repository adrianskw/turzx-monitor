#!/usr/bin/env bash
# One-time toolchain setup. Interactive: you review and accept the Android SDK
# licenses yourself. Safe to re-run.
set -euo pipefail
cd "$(dirname "$0")/.."

SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
CMDLINE_ZIP="commandlinetools-linux-15859902_latest.zip"
COMPILE_API="37.2"
IMAGE_API="37.0"
IMAGE="system-images;android-${IMAGE_API};android-wear-signed;x86_64"
AVD="pw5"

echo "==> JDK + Gradle (mise)"
mise trust -q
mise install

tmp=""
trap 'rm -rf "$tmp"' EXIT

SM="$SDK/cmdline-tools/latest/bin/sdkmanager"
if [[ ! -x "$SM" ]]; then
    echo "==> Android command-line tools -> $SDK"
    tmp="$(mktemp -d)"
    curl -fSL "https://dl.google.com/android/repository/$CMDLINE_ZIP" -o "$tmp/tools.zip"
    unzip -q "$tmp/tools.zip" -d "$tmp"
    mkdir -p "$SDK/cmdline-tools"
    mv "$tmp/cmdline-tools" "$SDK/cmdline-tools/latest"
fi

echo "==> Android SDK licenses (read and answer each prompt)"
mise exec -- "$SM" --licenses

echo "==> SDK packages"
mise exec -- "$SM" --install "platforms;android-${COMPILE_API}" "platform-tools" "build-tools;37.0.0" "emulator" "$IMAGE"

if ! mise exec -- avdmanager list avd -c | grep -qx "$AVD"; then
    echo "==> Wear OS emulator '$AVD'"
    echo no | mise exec -- avdmanager create avd -n "$AVD" -k "$IMAGE" -d wearos_large_round
fi

echo "==> Google WFF validator + memory footprint tool -> tools/wff/"
mkdir -p tools/wff
for jar in wff-validator.jar memory-footprint.jar; do
    curl -fsSL "https://github.com/google/watchface/releases/download/release/$jar" -o "tools/wff/$jar"
done

echo "==> Done. Next: 'watch emu' or 'watch pair' (see CLAUDE.md)."
