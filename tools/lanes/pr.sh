#!/bin/sh
# Push the current branch as agency-kernel-lanes[bot] and open its pull request (or report the existing one).
#   tools/lanes/pr.sh "<title>" "<body>"     (needs LANES_APP_ID and LANES_APP_KEY; see README.md)
# The app can push branches and open pull requests only: main, approval tags and workflow files are refused.
set -eu
cd "$(dirname "$0")/../.."
B=$(git rev-parse --abbrev-ref HEAD)
case "$B" in main|HEAD) echo "pr.sh: work on a branch, not $B" >&2; exit 64 ;; esac
# Kernel main as tools/mainref.py resolves it (origin/main, or KERNEL_MAIN_REF in a clone whose remote is the
# transport repository); no main ref stops here, before anything is pushed.
ref=$(python3 tools/mainref.py)
python3 tools/leak-check/check.py --range "$ref...HEAD"
T=$(tools/lanes/token.sh)
git push -q "https://x-access-token:$T@github.com/agency-kernel/kernel.git" "HEAD:refs/heads/$B"
A="Accept: application/vnd.github+json"
open=$(curl -fsS -H "Authorization: Bearer $T" -H "$A" "https://api.github.com/repos/agency-kernel/kernel/pulls?head=agency-kernel:$B&state=open" | python3 -c 'import sys,json;p=json.load(sys.stdin);print(p[0]["html_url"] if p else "")')
if [ -n "$open" ]; then echo "updated $open"; exit 0; fi
python3 -c 'import json,sys;print(json.dumps({"title":sys.argv[1],"body":sys.argv[2],"head":sys.argv[3],"base":"main"}))' "${1:?title}" "${2:-}" "$B" |
  curl -fsS -X POST -H "Authorization: Bearer $T" -H "$A" https://api.github.com/repos/agency-kernel/kernel/pulls -d @- |
  python3 -c 'import sys,json;print("opened", json.load(sys.stdin)["html_url"])'
