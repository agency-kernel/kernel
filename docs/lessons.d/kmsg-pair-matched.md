# Findings: kmsg/pair-matched

Same columns as [lessons.md](../lessons.md). Lane K-MSG, row 5 (f-messages-session), part 5.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kmsg-pair-1 | The standard text promised a weekly slot and a first session, which a new pair does not have | A new pair is told to its pupil, their guardians and its tutor, with what the pair holds; its sessions are announced when planned | kernel a_new_pair_learns_who_it_is; mutation kmsg-pair-family | 008 | enforced |
| kmsg-pair-2 | Loading the pairs an agency already has told every family that an old pair was new | A pair is news only if it began less than a week ago, or is still to begin | same kernel test; mutation kmsg-pair-not-old | 008 | enforced |
