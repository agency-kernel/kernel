# Lanes: how a coding session hands work over

Coding sessions ("lanes") push branches and open pull requests as the GitHub App `agency-kernel-lanes`, never as a
person. The app can write branches and pull requests on this repository only. A repository ruleset refuses its
pushes to `main` and to `approved/*` tags, and it has no permission on workflow files, so a lane cannot land or
approve its own work: a reviewer approves with `tools/merge-queue/approve.sh` and the queue lands it.

## Setup (once per session)

The session's environment provides `LANES_APP_ID` and `LANES_APP_KEY` (the app's private key, PEM text or base64).

```sh
git config user.name 'agency-kernel-lanes[bot]'
git config user.email '362483213+agency-kernel-lanes[bot]@users.noreply.github.com'
eval "$(tools/cloud-test/setup.sh pg)"     # Postgres for the kernel tests
```

## Hand-off

```sh
git switch -c <area>/<topic> origin/main     # branch from main
# ... work, commit, run the checks ...
tools/lanes/pr.sh "<title>" "<what it does, checks run, tier>"
```

`pr.sh` runs the leak check, pushes the branch with a one-hour token from `token.sh` and opens the pull request
(a second run pushes to the same pull request). Never put a person's name, handle or email in commits or files.
