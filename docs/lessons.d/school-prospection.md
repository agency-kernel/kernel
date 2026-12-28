| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| school-prospection-1 | A stage was a plain field: anyone who edits the record could skip steps, and nothing kept when each began | A stage with rules moves by a command, its allowed moves are the agency's setting, and its dates keep the first time | `prospection_goes_by_the_agencys_steps`; mutations `kppl-prospect-*` | - | enforced |
