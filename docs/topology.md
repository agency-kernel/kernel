# Production topology

Same components at every stage; growth adds zones, standby and replicas without code changes. Costs are planning
estimates, not quotes, and nothing is created without the owner's yes.

```mermaid
flowchart TB
  U[Users: web, mobile, API clients] -->|HTTPS| E[Edge: CDN, WAF, TLS, load balancer]
  Z[Zitadel identity] -.token keys.-> A2
  subgraph R[Region, private network, no public DB endpoint]
    subgraph ZA[Zone A]
      A1[API Rust + PgBouncer sidecar] 
      W1[Workers: outbox relay, flows, jobs]
      N1[NATS + Restate node]
    end
    subgraph ZB[Zone B]
      A2[API Rust + PgBouncer sidecar]
      W2[Workers]
      N2[NATS + Restate node]
    end
    P[(Postgres primary: shared tables, forced RLS)]
    S[(Sync standby, other zone)]
    RR[(Read replica: reports, exports, analytics feed)]
    O[(Own databases: large or regulated agencies)]
  end
  E --> A1 & A2
  A1 & A2 -->|transaction-mode pool| P
  A2 -->|router by placement| O
  P -->|WAL sync| S
  P -->|WAL async| RR
  P -->|WAL archive + base backups| OS[Object storage, copy in other region: PITR, files, Parquet]
  M[Monitoring: statement stats, plans over 200 ms, p95 per agency size, pool wait, replica lag]
```

## Rules

- The pooler runs next to the app (sidecar or same host): no extra network hop, transaction mode, TLS inside.
- No connection-pinning proxies (they pin on every per-transaction `set_config`).
- The database has no public endpoint. Admin access goes through a bastion with audited sessions.
- Point-in-time restore from the WAL archive; a restore drill every month, timed.
- A failover drill every quarter, under synthetic load: promote the sync standby, the app reconnects and retries
  (ADR 003 rule 5). Pass = 0 failed requests beyond the retry budget, 0 lost committed writes, time to recover
  recorded. The same drill restarts one pooler.
- App transactions are bounded (`transaction_timeout` 5 s on the app role); long work runs as jobs, not requests.
- Reports and exports read the replica; screens never compete with them.
- Large or regulated agencies get their own schema or database through placement (ADR 003).

## Stages

| Stage | Setup | About per month |
|---|---|---|
| Pilot, 10–50 agencies | One dedicated server (8 cores, 64 GB, NVMe) with API, PgBouncer, Postgres, NATS, Restate; WAL archive and backups to object storage | €60–120 |
| Growth, up to ~1,000 | Managed Postgres (4–8 vCPU, 32–64 GB) with zone-redundant standby and PITR; two zones of API and workers; three-node NATS | €400–900 |
| Scale | Adds read replica, own databases per large agency (billed to it), second region for residency | €1,200+ |

Cheaper option: stay on self-hosted dedicated servers longer (about 5x cheaper), at the price of running backups,
failover and upgrades yourself.
