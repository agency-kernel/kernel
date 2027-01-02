#!/usr/bin/env bash
# Frees disk on a GitHub-hosted runner before the test archives are extracted (orch #196: the merge run's test job ran
# out of space twice while nextest extracted all.tar.zst). Removes toolsets no job of this repository uses, then
# prints the free space into the log. Only a GitHub-hosted runner (which always sets RUNNER_ENVIRONMENT) loses them:
# on a self-hosted runner, or run by hand on someone's own machine, nothing is removed.
#   tools/ci/free-disk.sh          free it now
#   tools/ci/free-disk.sh start    free it in the background (the job's next steps run meanwhile); needs RUNNER_TEMP
#   tools/ci/free-disk.sh wait     wait for `start`, print its log, fail as it failed
# `start` and `wait` (1 Jan, orch #196): freeing took 1.4 to 3.0 min of every merge-run job, before its cache restore
# or its archive download, which need only a few GB of the runner's free space and now run while it frees. The runner
# ends a job's background processes only when the job ends, so the process outlives the step that started it.
set -euo pipefail
free_disk() {
  df -h / | tail -1 | awk '{print "free disk before: " $4}'
  if [ "${RUNNER_ENVIRONMENT:-}" != github-hosted ]; then
    echo "not a GitHub-hosted runner (RUNNER_ENVIRONMENT=${RUNNER_ENVIRONMENT:-unset}): nothing removed"
    return 0
  fi
  sudo rm -rf /usr/share/dotnet /usr/local/lib/android /opt/ghc /usr/local/.ghcup /opt/hostedtoolcache/CodeQL
  df -h /
}
case "${1:-}" in
  "") free_disk ;;
  start)
    dir="${RUNNER_TEMP:?free-disk.sh start needs RUNNER_TEMP}/free-disk"
    rm -rf "$dir" && mkdir -p "$dir"
    # The script itself, not the function: on the left of `||` bash ignores set -e, so a failed rm would read as
    # freed. The exit status is written last, so `wait` never reads a half-written log as finished.
    ( rc=0; bash "${BASH_SOURCE[0]}" > "$dir/log" 2>&1 || rc=$?; echo "$rc" > "$dir/rc.tmp"; mv "$dir/rc.tmp" "$dir/rc" ) \
      < /dev/null > /dev/null 2>&1 &
    echo "freeing disk in the background (pid $!); tools/ci/free-disk.sh wait before the archives"
    ;;
  wait)
    dir="${RUNNER_TEMP:?free-disk.sh wait needs RUNNER_TEMP}/free-disk"
    [ -d "$dir" ] || { echo "free-disk.sh wait: no \`start\` in this job ($dir missing)" >&2; exit 1; }
    for _ in $(seq 1 "${FREE_DISK_WAIT:-600}"); do
      [ -f "$dir/rc" ] && break
      sleep 1
    done
    [ -f "$dir/rc" ] || { echo "free-disk.sh wait: still freeing after ${FREE_DISK_WAIT:-600} s" >&2; exit 1; }
    cat "$dir/log"
    exit "$(cat "$dir/rc")"
    ;;
  *) echo "usage: $0 [start | wait]" >&2; exit 64 ;;
esac
