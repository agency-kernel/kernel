//! Deterministic seed: three tenants in three zones, an org tree with a sub-unit, real and synthetic parties,
//! series, sessions with every outcome, substitutes, missing and unsigned reports, and the time-zone edges
//! (a session across local midnight at a month end, one just after local midnight on a Monday).
use chrono::{Duration, NaiveDate, NaiveDateTime, NaiveTime, TimeZone};
use chrono_tz::Tz;
use uuid::Uuid;

pub struct Tenant {
    pub id: Uuid,
    pub name: &'static str,
    pub zone: &'static str,
    /// `Some(schema)`: the tenant is placed in its own schema (ADR 003), not in the shared tables.
    pub schema: Option<&'static str>,
    pub root: Uuid,
    pub region: Uuid,
    /// S1, S2 under the root; S3 under the region.
    pub sites: [Uuid; 3],
}

/// Fixed "now" of the seed: sessions after it are still planned.
pub const NOW: &str = "2026-03-10T12:00:00Z";

fn id(t: u8, kind: u8, n: u32) -> Uuid {
    let mut b = [0u8; 16];
    b[0] = 0x5e;
    b[1] = t;
    b[2] = kind;
    b[12..16].copy_from_slice(&n.to_be_bytes());
    b[6] = 0x40 | (b[6] & 0x0f);
    b[8] = 0x80 | (b[8] & 0x3f);
    Uuid::from_bytes(b)
}

pub fn tenants() -> Vec<Tenant> {
    [
        ("north", "Europe/Paris"),
        ("east", "America/New_York"),
        ("south", "Pacific/Auckland"),
    ]
    .iter()
    .enumerate()
    .map(|(i, (name, zone))| {
        let t = i as u8 + 1;
        Tenant {
            id: id(t, 0, 0),
            name,
            zone,
            schema: (t == 3).then_some("t_south"),
            root: id(t, 1, 0),
            region: id(t, 1, 1),
            sites: [id(t, 1, 10), id(t, 1, 11), id(t, 1, 12)],
        }
    })
    .collect()
}

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn ts(z: &Tz, d: NaiveDate, h: u32, m: u32) -> String {
    let local = NaiveDateTime::new(d, NaiveTime::from_hms_opt(h, m, 0).unwrap());
    z.from_local_datetime(&local).single().unwrap().to_rfc3339()
}

fn q(s: &str) -> String {
    format!("'{s}'")
}

/// SQL run by the database owner (the spike has no Party module, and outcomes are seeded directly instead of
/// through timer runs: the metrics read only materialised state).
pub fn sql() -> String {
    let mut s = String::new();
    let now = chrono::DateTime::parse_from_rfc3339(NOW)
        .unwrap()
        .timestamp();
    for (ti, t) in tenants().iter().enumerate() {
        let tn = ti as u8 + 1;
        let z: Tz = t.zone.parse().unwrap();
        let mut rng = Rng(0x9e37_79b9_7f4a_7c15 ^ (tn as u64) << 32);
        // A tenant placed in its own schema: the kernel creates its tables there (plus the spike-local
        // `parties`), the control-plane row says where it lives, and its rows are written in that schema.
        match t.schema {
            None => s.push_str(&format!(
                "INSERT INTO public.tenants (id, name) VALUES ({}, {});\n",
                q(&t.id.to_string()),
                q(t.name)
            )),
            Some(sc) => s.push_str(&format!(
                "SELECT kernel_create_tenant_schema('{sc}');\n\
                 CREATE TABLE {sc}.parties (LIKE public.parties INCLUDING ALL);\n\
                 SELECT kernel_protect('{sc}.parties'::regclass);\n\
                 INSERT INTO public.tenants (id, name, placement, schema_name) VALUES ({}, {}, 'own_schema', '{sc}');\n\
                 SET search_path = {sc};\n",
                q(&t.id.to_string()),
                q(t.name)
            )),
        }
        s.push_str(&format!(
            "INSERT INTO config_values (tenant_id, id, key, value) VALUES ('{}', '{}', 'tenant.time_zone', '\"{}\"');\n",
            t.id,
            id(tn, 9, 0),
            t.zone
        ));
        let mut clos = vec![(t.root, t.root), (t.region, t.region), (t.root, t.region)];
        for (i, site) in t.sites.iter().enumerate() {
            clos.push((*site, *site));
            clos.push((t.root, *site));
            if i == 2 {
                clos.push((t.region, *site));
            }
        }
        for (a, d) in clos {
            s.push_str(&format!(
                "INSERT INTO org_closure (tenant_id, ancestor, descendant) VALUES ('{}', '{a}', '{d}');\n",
                t.id
            ));
        }
        // Parties: 6 tutors (#5 synthetic), 24 learners (#21-23 synthetic, #19-20 inactive).
        let tutors: Vec<Uuid> = (0..6).map(|i| id(tn, 2, i)).collect();
        let learners: Vec<Uuid> = (0..24).map(|i| id(tn, 3, i)).collect();
        let site_of = |i: usize| t.sites[i % 3];
        for (i, p) in tutors.iter().enumerate() {
            s.push_str(&format!(
                "INSERT INTO parties (tenant_id, id, site_id, party_type, status, synthetic) VALUES ('{}', '{p}', '{}', 'tutor', 'active', {});\n",
                t.id,
                site_of(i),
                i == 5
            ));
        }
        for (i, p) in learners.iter().enumerate() {
            let status = if (19..=20).contains(&i) {
                "inactive"
            } else {
                "active"
            };
            s.push_str(&format!(
                "INSERT INTO parties (tenant_id, id, site_id, party_type, status, synthetic) VALUES ('{}', '{p}', '{}', 'learner', '{status}', {});\n",
                t.id,
                site_of(i),
                i >= 21
            ));
        }
        let period = id(tn, 4, 0);
        s.push_str(&format!(
            "INSERT INTO periods (tenant_id, id, org_unit_id, kind, name, starts_on, ends_on, time_zone, status) VALUES ('{}', '{period}', '{}', 'term', 'Winter', '2026-01-01', '2026-04-30', '{}', 'open');\n",
            t.id, t.root, t.zone
        ));
        // Series: learner i with tutor i % 6. Learners 6, 12 have none (unassigned); 13 has only an ended
        // series; 18 has only a series with the synthetic tutor (unassigned once synthetic rows are dropped);
        // every 4th learner has a second weekly series (distinct < count). Synthetic learner 22 has none.
        let mut series = Vec::new();
        for (i, l) in learners.iter().enumerate() {
            if i == 6 || i == 12 || i == 22 {
                continue;
            }
            let tutor = if i == 18 { 5 } else { i % 5 };
            let status = if i == 13 { "ended" } else { "active" };
            series.push((i, *l, tutors[tutor], site_of(i), status));
            if i % 4 == 0 && i != 18 {
                series.push((i, *l, tutors[(i + 2) % 5], site_of(i), "active"));
            }
        }
        let mut occ_n = 0u32;
        let mut part_n = 0u32;
        let mut rep_n = 0u32;
        let mut push_occ = |s: &mut String,
                            rng: &mut Rng,
                            sid: Option<Uuid>,
                            learner: Uuid,
                            tutor: Uuid,
                            substitute: Option<Uuid>,
                            site: Uuid,
                            start: String,
                            minutes: i64,
                            forced: Option<&str>| {
            occ_n += 1;
            let oid = id(tn, 6, occ_n);
            let st = chrono::DateTime::parse_from_rfc3339(&start).unwrap();
            let end = (st + Duration::minutes(minutes)).to_rfc3339();
            let status = match forced {
                Some(x) => x,
                None if st.timestamp() > now => "planned",
                None => match rng.below(100) {
                    0..60 => "done",
                    60..70 => "beneficiary_absent",
                    70..76 => "provider_absent",
                    76..80 => "missed",
                    80..92 => "cancelled",
                    92..96 => "archived",
                    _ => "done",
                },
            };
            let substitute = if status == "done" { substitute } else { None };
            s.push_str(&format!(
                "INSERT INTO occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, substitute_id, status, title, starts_at, ends_at, series_id, time_zone) VALUES ('{}', '{oid}', '{site}', '{tutor}', '{learner}', {}, '{status}', 'Session', '{start}', '{end}', {}, '{}');\n",
                t.id,
                substitute.map_or("NULL".into(), |x| q(&x.to_string())),
                sid.map_or("NULL".into(), |x| q(&x.to_string())),
                t.zone
            ));
            let provider_joined = matches!(status, "done" | "beneficiary_absent");
            let learner_joined = matches!(status, "done" | "provider_absent");
            let joined = |yes: bool, off: i64| {
                if yes {
                    q(&(st + Duration::minutes(off)).to_rfc3339())
                } else {
                    "NULL".into()
                }
            };
            let mut parts = vec![(
                tutor,
                "provider",
                joined(provider_joined && substitute.is_none(), 1),
            )];
            if let Some(sub) = substitute {
                parts.push((sub, "provider", joined(true, 2)));
            }
            parts.push((learner, "beneficiary", joined(learner_joined, 3)));
            for (p, role, j) in parts {
                part_n += 1;
                s.push_str(&format!(
                    "INSERT INTO participations (tenant_id, id, occurrence_id, site_id, party_id, role, joined_at) VALUES ('{}', '{}', '{oid}', '{site}', '{p}', '{role}', {j});\n",
                    t.id,
                    id(tn, 7, part_n)
                ));
            }
            if provider_joined && rng.below(100) >= 8 {
                rep_n += 1;
                let signed = rng.below(100) < 70;
                s.push_str(&format!(
                    "INSERT INTO reports (tenant_id, id, occurrence_id, site_id, author_id, beneficiary_id, status, signed_at) VALUES ('{}', '{}', '{oid}', '{site}', '{}', '{learner}', '{}', {});\n",
                    t.id,
                    id(tn, 8, rep_n),
                    substitute.unwrap_or(tutor),
                    if signed { "signed" } else { "draft" },
                    if signed { q(&end) } else { "NULL".into() }
                ));
            }
        };
        let base = NaiveDate::from_ymd_opt(2026, 1, 5).unwrap();
        for (k, (i, learner, tutor, site, status)) in series.iter().enumerate() {
            let sid = id(tn, 5, k as u32);
            let day = base + Duration::days((k % 5) as i64);
            let hour = 8 + ((i * 7 + k) % 13) as u32;
            let minute = if k % 2 == 0 { 0 } else { 30 };
            let minutes = if k % 3 == 0 { 90 } else { 60 };
            let start = ts(&z, day, hour, minute);
            s.push_str(&format!(
                "INSERT INTO series (tenant_id, id, site_id, provider_id, beneficiary_id, period_id, title, status, starts_at, time_zone, rrule, duration_minutes, horizon_end) VALUES ('{}', '{sid}', '{site}', '{tutor}', '{learner}', '{period}', 'Weekly', '{status}', '{start}', '{}', 'FREQ=WEEKLY;COUNT=12', {minutes}, '2026-04-30T00:00:00Z');\n",
                t.id, t.zone
            ));
            let weeks = if *status == "ended" { 4 } else { 12 };
            for w in 0..weeks {
                let d = day + Duration::weeks(w);
                let sub = (k + w as usize).is_multiple_of(7);
                let substitute = sub.then(|| tutors[(i + 1) % 5]);
                push_occ(
                    &mut s,
                    &mut rng,
                    Some(sid),
                    *learner,
                    *tutor,
                    substitute,
                    *site,
                    ts(&z, d, hour, minute),
                    minutes,
                    None,
                );
            }
        }
        // Time-zone edges, all held: 23:30 local on 31 January for 60 min (across local midnight and the month
        // end), and 00:15 local on Monday 2 February (the previous day and week in UTC for two of the zones).
        let jan31 = NaiveDate::from_ymd_opt(2026, 1, 31).unwrap();
        let feb2 = NaiveDate::from_ymd_opt(2026, 2, 2).unwrap();
        for (d, h, m) in [(jan31, 23, 30), (feb2, 0, 15)] {
            push_occ(
                &mut s,
                &mut rng,
                None,
                learners[1],
                tutors[1],
                None,
                site_of(1),
                ts(&z, d, h, m),
                60,
                Some("done"),
            );
        }
        if t.schema.is_some() {
            s.push_str("RESET search_path;\n");
        }
    }
    s
}
