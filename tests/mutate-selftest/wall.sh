#!/usr/bin/env bash
# A pretend wall for the mutation runner's self-test: the "test" passes while the guard line is present.
# WALL_CONF: the file to read (default wall.conf next to this script; wall-built.sh passes its "binary").
conf="${WALL_CONF:-$(dirname "$0")/wall.conf}"
if grep -q '^guard=on$' "$conf"; then echo "wall holds"; exit 0; fi
if grep -q '^guard=broken$' "$conf"; then echo "error[E0425]: cannot find value \`guard\`"; exit 101; fi
if grep -q '^guard=other$' "$conf"; then echo "some other test failed"; exit 1; fi
if grep -q '^guard=removed$' "$conf"; then echo "wall breached: guard removed"; exit 1; fi
echo "wall holds (it does not check anything)"; exit 0
