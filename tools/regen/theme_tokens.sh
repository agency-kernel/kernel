#!/bin/sh
# The core design tokens for the server (crates/manifest/src/theme.rs): the UI's own files, copied.
set -eu
from=spikes/s4-ui/fixtures/core
mkdir -p crates/manifest/generated
cp "$from/tokens.core.tokens.json" "$from/tokens.resolver.json" crates/manifest/generated/
