#!/bin/sh

set -eu

repo="https://github.com/allanyung/xpdelve"
api="https://api.github.com/repos/allanyung/xpdelve"

if [ -n "${XPDELVE_VERSION:-}" ]; then
  tag="v${XPDELVE_VERSION#v}"
elif [ -n "${XPDELVE_PRERELEASE:-}" ]; then
  tag="$(curl -fsSL "$api/releases?per_page=1" |
    sed -n 's/.*"tag_name": *"\([^"]*\)".*/\1/p' | head -n 1)"
else
  tag="$(curl -fsSL -o /dev/null -w '%{url_effective}' "$repo/releases/latest")" || {
    printf 'Could not find a stable xpdelve release. Set XPDELVE_PRERELEASE=1 or XPDELVE_VERSION.\n' >&2
    exit 1
  }
  tag="${tag##*/}"
fi
version="${tag#v}"

case "$tag" in
  v[0-9]*) ;;
  *)
    printf 'Could not determine the xpdelve version to install (got "%s")\n' "$tag" >&2
    exit 1
    ;;
esac

case "$(uname -s)" in
  Linux) os="Linux" ;;
  Darwin) os="Darwin" ;;
  *)
    printf 'Unsupported operating system: %s\n' "$(uname -s)" >&2
    exit 1
    ;;
esac

case "$(uname -m)" in
  x86_64|amd64) arch="x86_64" ;;
  arm64|aarch64) arch="arm64" ;;
  *)
    printf 'Unsupported architecture: %s\n' "$(uname -m)" >&2
    exit 1
    ;;
esac

archive="xpdelve_${version}_${os}_${arch}.tar.gz"
tmpdir="$(mktemp -d)"
trap 'rm -rf "$tmpdir"' EXIT

printf 'Downloading xpdelve %s for %s/%s...\n' "$version" "$os" "$arch"
curl -fsSL "$repo/releases/download/$tag/$archive" -o "$tmpdir/$archive"
curl -fsSL "$repo/releases/download/$tag/$archive.sha256" -o "$tmpdir/$archive.sha256"

if command -v sha256sum >/dev/null 2>&1; then
  (cd "$tmpdir" && sha256sum -c "$archive.sha256" >/dev/null)
elif command -v shasum >/dev/null 2>&1; then
  (cd "$tmpdir" && shasum -a 256 -c "$archive.sha256" >/dev/null)
else
  printf 'Neither sha256sum nor shasum is available to verify the download\n' >&2
  exit 1
fi
tar -xzf "$tmpdir/$archive" -C "$tmpdir"
mkdir -p "$HOME/.local/bin"
install -m 0755 "$tmpdir/xpdelve" "$HOME/.local/bin/xpdelve"

if [ "$os" = "Darwin" ]; then
  xattr -d com.apple.quarantine "$HOME/.local/bin/xpdelve" 2>/dev/null || true
fi

printf 'Installed xpdelve %s to %s/.local/bin/xpdelve\n' "$version" "$HOME"
