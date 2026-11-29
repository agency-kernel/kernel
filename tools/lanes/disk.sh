#!/usr/bin/env bash
# Free space before a build or test run: the disk under the repository, the cargo target dir and TMPDIR (mutation
# scratch copies), and the data dir of the cloud-test Postgres container when it runs on tmpfs (every test makes a
# database there). Two lane runs died of a full disk: Postgres' tmpfs filled during tests plus mutations, and the
# linker died with a bus error. Both were found only after a failed run and a clean-up by hand.
#
#   tools/lanes/disk.sh             # exit 0 when there is room; exit 3 below a threshold, naming what to delete
#   tools/lanes/disk.sh --report    # also list what can be deleted when there is room
#
# Thresholds (whole GiB): LANE_MIN_FREE_GB (default 10) per filesystem; LANE_MIN_PG_FREE_GB (default 2) for the
# Postgres tmpfs. The container is CLOUD_PG_NAME (default ap-cloud-pg, as tools/cloud-test/setup.sh). Sizes are
# measured with du when the space is low (or with --report), so the list says what each deletion frees.
# Runs on bash 3.2 (macOS). Exit 3 is its own code: check.sh reports it as the `disk` step and builds nothing.
set -uo pipefail
cd "$(dirname "$0")/../.."

MIN_GB="${LANE_MIN_FREE_GB:-10}"
MIN_PG_GB="${LANE_MIN_PG_FREE_GB:-2}"
PG_NAME="${CLOUD_PG_NAME:-ap-cloud-pg}"
PG_DATA=/var/lib/postgresql/data
REPORT=0
[ "${1:-}" = --report ] && REPORT=1
case "$MIN_GB$MIN_PG_GB" in *[!0-9]*) echo "disk.sh: LANE_MIN_FREE_GB and LANE_MIN_PG_FREE_GB are whole GiB" >&2; exit 64 ;; esac

# KiB as a short size: 512K, 3.4G.
human() { awk -v k="$1" 'BEGIN { if (k >= 1048576) printf "%.1fG", k / 1048576; else if (k >= 1024) printf "%.0fM", k / 1024; else printf "%dK", k }'; }
# Available KiB and mount point of the filesystem holding $1 (POSIX df: the same columns on Linux and macOS).
df_line() { df -Pk "$1" 2>/dev/null | awk 'NR == 2 { print $4, $6 }'; }
# KiB used under $1 (0 when it does not exist).
size_of() { if [ -e "$1" ]; then du -sk "$1" 2>/dev/null | awk '{ s += $1 } END { print s + 0 }'; else echo 0; fi; }

low=0
seen=""
target="${CARGO_TARGET_DIR:-target}"
for path in . "$target" "${TMPDIR:-/tmp}"; do
  [ -e "$path" ] || path=$(dirname "$path")
  line=$(df_line "$path")
  [ -n "$line" ] || { echo "disk: cannot read free space of $path (df)"; low=1; continue; }
  avail=${line%% *}
  mount=${line#* }
  case " $seen " in *" $mount "*) continue ;; esac
  seen="$seen $mount"
  if [ "$avail" -lt $((MIN_GB * 1048576)) ]; then
    echo "disk: $mount has $(human "$avail") free, below ${MIN_GB}G (LANE_MIN_FREE_GB): LOW"
    low=1
  else
    echo "disk: $mount has $(human "$avail") free (at least ${MIN_GB}G): ok"
  fi
done

pg_low=0
pg_used=""
if command -v docker > /dev/null 2>&1 \
  && [ "$(docker container inspect -f '{{.State.Status}}' "$PG_NAME" 2>/dev/null)" = running ]; then
  tmpfs=$(docker container inspect -f '{{range $k, $v := .HostConfig.Tmpfs}}{{$k}} {{end}}' "$PG_NAME" 2>/dev/null)
  case " $tmpfs " in
    *" $PG_DATA "*)
      line=$(docker exec "$PG_NAME" df -Pk "$PG_DATA" 2>/dev/null | awk 'NR == 2 { print $3, $4 }')
      if [ -z "$line" ]; then
        echo "postgres: cannot read free space of $PG_NAME:$PG_DATA: LOW"; pg_low=1
      else
        pg_used=${line%% *}
        avail=${line#* }
        if [ "$avail" -lt $((MIN_PG_GB * 1048576)) ]; then
          echo "postgres: $PG_NAME tmpfs $PG_DATA has $(human "$avail") free, below ${MIN_PG_GB}G (LANE_MIN_PG_FREE_GB): LOW"
          pg_low=1
        else
          echo "postgres: $PG_NAME tmpfs $PG_DATA has $(human "$avail") free (at least ${MIN_PG_GB}G): ok"
        fi
      fi ;;
  esac
fi

if [ $((low + pg_low)) -eq 0 ] && [ "$REPORT" -eq 0 ]; then exit 0; fi

# What to delete, biggest first, with what each frees now. Nothing is deleted here.
items=""
add() { # add <KiB> <command> <why>
  [ "$1" -gt 0 ] || return 0
  items="$items$1	$2	$3
"
}
if [ "$low" -eq 1 ] || [ "$REPORT" -eq 1 ]; then
  for d in "$target"/*/incremental; do
    [ -d "$d" ] && add "$(size_of "$d")" "rm -rf $d" "cargo's incremental cache: rebuilt as needed"
  done
  for d in "${TMPDIR:-/tmp}"/mutate-scratch.*; do
    [ -d "$d" ] && add "$(size_of "$d")" "rm -rf $d" "a mutation scratch copy left by a stopped scripts/mutate.sh"
  done
  if [ -n "${MUTATE_SCRATCH:-}" ]; then
    for d in "$MUTATE_SCRATCH"/repo "$MUTATE_SCRATCH"/target "$MUTATE_SCRATCH"/j*/repo "$MUTATE_SCRATCH"/j*/target; do
      [ -d "$d" ] && add "$(size_of "$d")" "rm -rf $d" "mutation builds in MUTATE_SCRATCH (logs stay)"
    done
  fi
  for d in spikes/*/target; do
    [ -d "$d" ] && add "$(size_of "$d")" "rm -rf $d" "a spike's own target dir"
  done
  [ -d "$target" ] && add "$(size_of "$target")" "cargo clean" "the whole target dir: the next build starts cold"
fi
if [ -n "$pg_used" ] && { [ "$pg_low" -eq 1 ] || [ "$REPORT" -eq 1 ]; }; then
  add "$pg_used" "tools/cloud-test/setup.sh reset" "Postgres test databases (recreates the container, about 2 s)"
fi
if [ -n "$items" ]; then
  echo
  echo "What to delete (frees, command, what it is):"
  printf '%s' "$items" | sort -t '	' -k1,1nr | while IFS='	' read -r kib cmd why; do
    printf '  %7s  %-48s %s\n' "$(human "$kib")" "$cmd" "$why"
  done
fi
if [ $((low + pg_low)) -gt 0 ]; then
  echo
  echo "disk.sh: not enough free space for a build and test run; delete from the list above, then run again"
  exit 3
fi
exit 0
