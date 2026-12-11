#!/bin/bash
set -euo pipefail

cache=$1
work=$2
runtime=$3
identity=$4

matches() {
  local actual
  [[ -f "$1" ]] || return 1
  actual=$(/usr/bin/shasum -a "$2" "$1")
  [[ "${actual%% *}" == "$3" ]]
}

download() {
  local file=$1 algorithm=$2 digest=$3 url=$4
  shift 4
  if matches "$file" "$algorithm" "$digest"; then
    return
  fi
  /usr/bin/curl -fLsS --retry 4 --retry-all-errors --connect-timeout 10 --max-time 600 \
    "$@" "$url" -o "$work/download"
  if ! matches "$work/download" "$algorithm" "$digest"; then
    echo "Checksum mismatch for $(basename "$file")." >&2
    exit 1
  fi
  mv "$work/download" "$file"
}

git_archive="$cache/git-2.53.0.tar.gz"
download "$git_archive" 256 0492bcd8a9fc99bedca75dbec7c8c15b24dd1501c82d4518294ee0850f91f219 \
  https://codeload.github.com/git/git/tar.gz/refs/tags/v2.53.0
/usr/bin/tar -xzf "$git_archive" -C "$work"
git_src="$work/git-2.53.0"
git_flags=(prefix=/usr RUNTIME_PREFIX=YesPlease INSTALL_SYMLINKS=YesPlease
  NO_GETTEXT=YesPlease NO_TCLTK=YesPlease NO_OPENSSL=YesPlease NO_EXPAT=YesPlease
  NO_PERL=YesPlease NO_PYTHON=YesPlease MACOSX_DEPLOYMENT_TARGET=11.0 DESTDIR="$work/git")
echo "Building relocatable Git..."
if ! /usr/bin/make -C "$git_src" -j"$(sysctl -n hw.logicalcpu)" "${git_flags[@]}" install >"$work/git.log" 2>&1 ||
   ! /usr/bin/make -C "$git_src/contrib/credential/osxkeychain" "${git_flags[@]}" \
     LIBC_CONTAINS_LIBINTL=YesPlease CPPFLAGS="-DNO_OPENSSL -DNO_GETTEXT -DNO_ICONV" install >>"$work/git.log" 2>&1; then
  tail -60 "$work/git.log" >&2
  exit 1
fi

gh_archive="$cache/gh-2.92.0-arm64.tar.gz"
gh_digest=4b2c23c140b798061e5cadbfcc26d7333537db438e53aa7b05461948382ca147
if ! matches "$gh_archive" 256 "$gh_digest"; then
  token=$(/usr/bin/curl -fLsS --retry 4 --retry-all-errors --connect-timeout 10 --max-time 30 \
    'https://ghcr.io/token?service=ghcr.io&scope=repository:homebrew/core/gh:pull' |
    node -p 'JSON.parse(require("fs").readFileSync(0, "utf8")).token')
  download "$gh_archive" 256 "$gh_digest" \
    "https://ghcr.io/v2/homebrew/core/gh/blobs/sha256:$gh_digest" -H "Authorization: Bearer $token"
fi
/usr/bin/tar -xzf "$gh_archive" -C "$work" gh/2.92.0/bin/gh gh/2.92.0/LICENSE

codex_archive="$cache/codex-0.174.0.tgz"
codex_license="$cache/codex-0.174.0.LICENSE"
download "$codex_archive" 512 89ed09673bf52cdf637db0fca8d1d815214d29d71aba97f31f2c655c4c88a66c889803aadc77f91a3d05bd0c9b80f223ef08406f2a4333b626f3291fd8054034 \
  https://registry.npmjs.org/@openai/codex/-/codex-0.174.0-darwin-arm64.tgz
download "$codex_license" 256 d17f227e4df5da1600391338865ce0f3055211760a36688f816941d58232d8dc \
  https://raw.githubusercontent.com/openai/codex/rust-v0.174.0/LICENSE
/usr/bin/tar -xzf "$codex_archive" -C "$work"

mv "$work/git/usr" "$runtime"
mv "$work/package/vendor/aarch64-apple-darwin" "$runtime/codex"
ln -s ../codex/bin/codex "$runtime/bin/codex"
install -m 755 "$work/gh/2.92.0/bin/gh" "$runtime/bin/gh"
mkdir -p "$runtime/licenses"
install -m 644 "$git_archive" "$runtime/licenses/git-2.53.0.tar.gz"
install -m 644 "$git_src/COPYING" "$runtime/licenses/git.txt"
install -m 644 "$work/gh/2.92.0/LICENSE" "$runtime/licenses/gh.txt"
install -m 644 "$codex_license" "$runtime/licenses/codex.txt"

if [[ "$identity" != - ]]; then
  # The upstream Codex payload has its own signature and entitlements.
  while IFS= read -r -d '' file; do
    if /usr/bin/file -b "$file" | /usr/bin/grep -q '^Mach-O'; then
      /usr/bin/codesign --force --sign "$identity" --timestamp --options runtime "$file"
    fi
  done < <(find "$runtime/bin" "$runtime/libexec" -type f -print0)
fi
