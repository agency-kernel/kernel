#!/usr/bin/env bash
# Frees disk on a GitHub-hosted runner before the test archives are extracted (orch #196: the merge run's test job ran
# out of space twice while nextest extracted all.tar.zst). Removes toolsets no job of this repository uses, then
# prints the free space into the log. Nothing to do on a self-hosted runner, whose disk is its own.
set -euo pipefail
df -h / | tail -1 | awk '{print "free disk before: " $4}'
if [ "${RUNNER_ENVIRONMENT:-github-hosted}" = self-hosted ]; then
  echo "self-hosted runner: nothing removed"
  exit 0
fi
sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /usr/local/.ghcup /opt/hostedtoolcache/CodeQL
df -h /
