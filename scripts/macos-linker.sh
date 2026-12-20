#!/bin/sh
# The linker cargo uses on macOS (see .cargo/config.toml): the system's
# `cc`, except when the newest SDK is for a newer macOS than this Mac runs
# (the macOS 27 SDK on macOS 26 makes the linker fail with "tapi error ...
# unknown architecture"). Then it links against the newest SDK made for
# this macOS instead, if one is installed, and says so once per build.
# A SDKROOT you set yourself always wins: xcrun reports that SDK, so
# nothing changes.
os_major="$(sw_vers -productVersion 2>/dev/null | cut -d. -f1)"
sdk_ver="$(xcrun --show-sdk-version 2>/dev/null)"
sdk_major="${sdk_ver%%.*}"
case "$os_major$sdk_major" in
  *[!0-9]* | "") exec cc "$@" ;;
esac
if [ "$sdk_major" -le "$os_major" ]; then
  exec cc "$@"
fi
sdk=""
for d in /Library/Developer/CommandLineTools/SDKs "$(xcode-select -p 2>/dev/null)/Platforms/MacOSX.platform/Developer/SDKs"; do
  [ -d "$d" ] || continue
  for s in "$d"/MacOSX"$os_major".*.sdk "$d"/MacOSX"$os_major".sdk; do
    [ -d "$s" ] && sdk="$s"
  done
done
if [ -z "$sdk" ]; then
  echo "cubiq: the macOS $sdk_ver SDK is newer than this Mac (macOS $os_major) and no macOS $os_major SDK was found; if linking fails, install one and set SDKROOT (README.md, Troubleshooting)" >&2
  exec cc "$@"
fi
export SDKROOT="$sdk"
# rustc names the SDK it found itself: point that at the one chosen too.
n=$#
prev=""
for a in "$@"; do
  case "$prev" in
    -isysroot | -syslibroot) a="$sdk" ;;
  esac
  set -- "$@" "$a"
  prev="$a"
done
shift "$n"
exec cc "$@"
