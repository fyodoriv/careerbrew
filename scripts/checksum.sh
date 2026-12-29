#!/usr/bin/env bash
# Source once. Arrays work both in pipelines and as the command for xargs.
# Keep existing SHA-1 build stamps. A minimal host with only sha256sum
# has no previous shasum build to reuse. Git keys always require SHA-1.
if command -v shasum >/dev/null; then
  sha256_cmd=(shasum -a 256)
  sha1_cmd=(shasum)
else
  sha256_cmd=(sha256sum)
  sha1_cmd=(sha1sum)
fi
cache_cmd=("${sha1_cmd[@]}")
if ! command -v "${cache_cmd[0]}" >/dev/null; then cache_cmd=("${sha256_cmd[@]}"); fi
