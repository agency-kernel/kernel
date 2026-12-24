# Findings: kconn/worker-ready-line (the worker says when it runs, and keeps an early stop)

Rows to fold into [lessons.md](../lessons.md) and [guards.md](../guards.md) at merge. Same columns.

| # | What happened | Rule | Check | ADR | Status |
|---|---|---|---|---|---|
| kconn-worker-ready-line-1 | The worker made a new signal listener for each wait, and each one registered at its first poll. A SIGTERM before the first ended the process at once; one between the role check and the loop was seen by neither, so the worker ran on until the platform killed it | A process makes one listener, first thing (`worker::stop_signal` listens from the call), and uses it for every wait | `worker::tests::a_stop_sent_before_anyone_waits_is_kept`, mutation `worker-stop-kept`. No test catches a second listener made in `main.rs`: the gap is too short to hit on purpose | 027 | enforced |
| kconn-worker-ready-line-2 | `the_worker_drains_on_sigterm_and_exits` slept 2 seconds and then sent SIGTERM; on a slow runner the worker was not in its loop yet, and the merge queue went red on branches that never touched it | A test of a process waits for a line the process prints (`worker running`), with a time limit, never for a fixed time | `roles.rs` `the_worker_drains_on_sigterm_and_exits` | 027 | enforced |
