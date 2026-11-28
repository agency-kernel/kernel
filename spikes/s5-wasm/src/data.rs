//! In-memory stand-in for the kernel query port: tenant partition first (the RLS wall), then a Cedar point
//! decision for the acting principal, then field rules. The plugin never sees how a record was filtered:
//! "not visible" and "does not exist" look the same.

use cedar_policy::{
    Authorizer, Context, Decision, Entities, Entity, EntityUid, PolicySet, Request, RestrictedExpression,
};
use std::collections::{HashMap, HashSet};
use std::str::FromStr;
use std::time::{Duration, Instant};

/// The port did not answer before the call's deadline (production: Postgres `statement_timeout` set from it).
#[derive(Debug)]
pub struct PortTimeout;

const POLICIES: &str = r#"
permit (principal in Role::"coordinator", action == Action::"read", resource)
when { resource.tenant == principal.tenant };

permit (principal in Role::"tutor", action == Action::"read", resource)
when { resource.tenant == principal.tenant && resource has owner && resource.owner == principal };
"#;

/// Fields only coordinators may see (a field rule, applied after the Cedar decision).
const COORDINATOR_ONLY_FIELDS: &[&str] = &["notes"];

#[derive(Clone, Debug)]
pub struct Principal {
    pub tenant: String,
    pub user: String,
    pub roles: Vec<String>,
}

impl Principal {
    pub fn new(tenant: &str, user: &str, roles: &[&str]) -> Self {
        Principal { tenant: tenant.into(), user: user.into(), roles: roles.iter().map(|r| r.to_string()).collect() }
    }
}

#[derive(Clone, Debug)]
pub struct Record {
    pub tenant: String,
    pub collection: String,
    pub id: String,
    /// User id the record belongs to (tutor of an occurrence); empty when nobody owns it.
    pub owner: String,
    pub fields: Vec<(String, String)>,
}

pub struct Data {
    /// Partitioned by tenant, like RLS: a lookup can only ever touch the caller's partition.
    by_tenant: HashMap<String, HashMap<(String, String), Record>>,
    policies: PolicySet,
    authorizer: Authorizer,
    /// Simulated backend latency per query (tests of host-call deadlines).
    latency: Duration,
}

fn uid(ty: &str, id: &str) -> EntityUid {
    EntityUid::from_str(&format!("{ty}::{}", serde_json::to_string(id).unwrap())).expect("entity uid")
}

impl Data {
    pub fn new(records: Vec<Record>) -> Self {
        let mut by_tenant: HashMap<String, HashMap<(String, String), Record>> = HashMap::new();
        for r in records {
            by_tenant.entry(r.tenant.clone()).or_default().insert((r.collection.clone(), r.id.clone()), r);
        }
        Data {
            by_tenant,
            policies: PolicySet::from_str(POLICIES).expect("policies"),
            authorizer: Authorizer::new(),
            latency: Duration::ZERO,
        }
    }

    pub fn with_latency(mut self, latency: Duration) -> Self {
        self.latency = latency;
        self
    }

    /// Two tenants, `per_tenant` occurrences each, 5 tutors per tenant, plus one invoice per tenant.
    /// Ids are opaque and unique across tenants, so a plugin can learn another tenant's id out of band.
    pub fn seed(per_tenant: usize) -> Self {
        let mut recs = Vec::new();
        let mut n: u64 = 0x5eed;
        for tenant in ["t-a", "t-b"] {
            for i in 0..per_tenant {
                n = n.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                let tutor = format!("{tenant}-tutor-{}", i % 5);
                recs.push(Record {
                    tenant: tenant.into(),
                    collection: "occurrences".into(),
                    id: format!("occ-{:016x}", n),
                    owner: tutor,
                    fields: vec![
                        ("title".into(), format!("Session {i} of {tenant}")),
                        ("starts_at".into(), format!("2026-12-{:02}T{:02}:00:00Z", 1 + i % 28, 8 + i % 10)),
                        ("notes".into(), format!("private note {i} of {tenant}")),
                    ],
                });
            }
            recs.push(Record {
                tenant: tenant.into(),
                collection: "invoices".into(),
                id: format!("inv-{tenant}-1"),
                owner: String::new(),
                fields: vec![("amount".into(), "1200.00".into())],
            });
        }
        Data::new(recs)
    }

    pub fn ids(&self, tenant: &str, collection: &str) -> Vec<String> {
        let mut v: Vec<String> = self
            .by_tenant
            .get(tenant)
            .map(|m| m.values().filter(|r| r.collection == collection).map(|r| r.id.clone()).collect())
            .unwrap_or_default();
        v.sort();
        v
    }

    pub fn get_raw(&self, tenant: &str, collection: &str, id: &str) -> Option<&Record> {
        self.by_tenant.get(tenant)?.get(&(collection.to_string(), id.to_string()))
    }

    /// Cedar point decision: may `p` read `r`?
    pub fn allowed(&self, p: &Principal, r: &Record) -> bool {
        let p_uid = uid("User", &p.user);
        let r_uid = uid(&cedar_type(&r.collection), &r.id);
        let parents: HashSet<EntityUid> = p.roles.iter().map(|role| uid("Role", role)).collect();
        let principal = Entity::new(
            p_uid.clone(),
            HashMap::from([("tenant".to_string(), RestrictedExpression::new_entity_uid(uid("Tenant", &p.tenant)))]),
            parents,
        )
        .expect("principal entity");
        let mut attrs =
            HashMap::from([("tenant".to_string(), RestrictedExpression::new_entity_uid(uid("Tenant", &r.tenant)))]);
        // No owner: the attribute is absent (never `User::""`, which an empty user id would match).
        if !r.owner.is_empty() {
            attrs.insert("owner".to_string(), RestrictedExpression::new_entity_uid(uid("User", &r.owner)));
        }
        let resource = Entity::new(r_uid.clone(), attrs, HashSet::new())
        .expect("resource entity");
        let entities = Entities::from_entities([principal, resource], None).expect("entities");
        let req = Request::new(p_uid, uid("Action", "read"), r_uid, Context::empty(), None).expect("request");
        self.authorizer.is_authorized(&req, &self.policies, &entities).decision() == Decision::Allow
    }

    /// The query port with a deadline. A slow backend is abandoned at the deadline instead of holding the call:
    /// the epoch deadline cannot interrupt a host function, so the port enforces the remaining time itself.
    pub fn query_until(
        &self,
        tenant: &str,
        p: &Principal,
        collection: &str,
        id: &str,
        deadline: Instant,
    ) -> Result<Option<Record>, PortTimeout> {
        if !self.latency.is_zero() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if self.latency > remaining {
                std::thread::sleep(remaining);
                return Err(PortTimeout);
            }
            std::thread::sleep(self.latency);
        }
        Ok(self.query(tenant, p, collection, id))
    }

    /// The query port. `tenant` is the call's tenant, fixed by the host, never chosen by the plugin.
    pub fn query(&self, tenant: &str, p: &Principal, collection: &str, id: &str) -> Option<Record> {
        if p.tenant != tenant {
            return None;
        }
        let r = self.get_raw(tenant, collection, id)?;
        if !self.allowed(p, r) {
            return None;
        }
        let coordinator = p.roles.iter().any(|x| x == "coordinator");
        let mut out = r.clone();
        if !coordinator {
            out.fields.retain(|(k, _)| !COORDINATOR_ONLY_FIELDS.contains(&k.as_str()));
        }
        Some(out)
    }
}

fn cedar_type(collection: &str) -> String {
    match collection {
        "occurrences" => "Occurrence".into(),
        "invoices" => "Invoice".into(),
        other => format!("Unknown_{}", other.replace(|c: char| !c.is_ascii_alphanumeric(), "_")),
    }
}
