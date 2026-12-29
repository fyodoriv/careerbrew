#!/usr/bin/env bash
# Source once. Arrays work both in pipelines and as the command for xargs.
# Only input-key needs SHA-1 for parity with the native Git cache key.
if command -v shasum >/dev/null; then
  sha256_cmd=(shasum -a 256)
  sha1_cmd=(shasum)
else
  sha256_cmd=(sha256sum)
  sha1_cmd=(sha1sum)
fi
