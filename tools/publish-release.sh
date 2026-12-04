#!/usr/bin/env bash
# Publish only checked archives; never move a version tag.
set -euo pipefail

: "${GITHUB_REF:?Set GITHUB_REF to the version tag.}"

if [[ "$GITHUB_REF" != refs/tags/v[0-9]* ]]; then
  printf '::error::Only version tags publish releases.\n' >&2
  exit 1
fi

tag=${GITHUB_REF#refs/tags/}
version=$(awk -F '"' '/^version[[:space:]]*=/ {print $2; exit}' Cargo.toml)
if test "${tag#v}" != "$version"; then
  printf '::error::Tag %s does not match Cargo version %s.\n' \
    "$tag" "$version" >&2
  exit 1
fi

prerelease=false
latest=true
if [[ "${version%%+*}" == *-* ]]; then
  prerelease=true
  latest=false
fi

archives=(FastFill-windows-x64.zip FastFill-linux-x64.tar.gz
  FastFill-macos-universal.zip FastFill-web.tar.gz)
for archive in "${archives[@]}"; do
  test -s "$archive" || {
    printf '::error::Missing or empty archive: %s\n' "$archive" >&2
    exit 1
  }
done

if ! draft=$(gh release view "$tag" --json isDraft --jq .isDraft); then
  gh release create "$tag" --draft --title "FastFill $version" \
    "--prerelease=$prerelease" --latest=false --verify-tag --generate-notes
  draft=true
fi

if test "$draft" = true; then
  # Retries may replace staged assets. Published sets are immutable.
  gh release upload "$tag" "${archives[@]}" --clobber
elif test "$draft" != false; then
  printf '::error::Could not determine whether %s is a draft.\n' "$tag" >&2
  exit 1
fi

uploaded=$(gh release view "$tag" --json assets \
  --jq '.assets[] | select(.size > 0) | .name')
for archive in "${archives[@]}"; do
  if ! grep -Fxq -- "$archive" <<< "$uploaded"; then
    printf '::error::Release %s is missing %s.\n' "$tag" "$archive" >&2
    exit 1
  fi
done

if test "$draft" = true; then
  gh release edit "$tag" --draft=false "--latest=$latest"
fi
