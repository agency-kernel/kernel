//! Small seeded worlds: tenants with an org tree (network, 3 regions, 4 sites each) and people.
use kernel_api::{ActorId, RequestCtx, TenantId};
use tokio_postgres::Client;
use uuid::Uuid;

pub(crate) const NOW: i64 = 1_790_000_000;

pub(crate) struct Org {
    pub net: Uuid,
    pub regions: Vec<Uuid>,
    /// `sites[region][site]`.
    pub sites: Vec<Vec<Uuid>>,
}

impl Org {
    pub(crate) fn all_nodes(&self) -> Vec<Uuid> {
        let mut v = vec![self.net];
        v.extend(&self.regions);
        v.extend(self.sites.iter().flatten());
        v
    }
    pub(crate) fn all_sites(&self) -> Vec<Uuid> {
        self.sites.iter().flatten().copied().collect()
    }
    /// Ancestors of a node, itself included.
    pub(crate) fn ancestors(&self, node: Uuid) -> Vec<Uuid> {
        if node == self.net {
            return vec![node];
        }
        for (r, reg) in self.regions.iter().enumerate() {
            if *reg == node {
                return vec![node, self.net];
            }
            if self.sites[r].contains(&node) {
                return vec![node, *reg, self.net];
            }
        }
        vec![node]
    }
}

pub(crate) struct TenantFx {
    pub id: TenantId,
    pub org: Org,
    pub tutors: Vec<Uuid>,
    pub children: Vec<Uuid>,
}

pub(crate) fn ctx(t: TenantId, actor: Uuid) -> RequestCtx {
    RequestCtx::user(t, ActorId(actor))
}

pub(crate) async fn add_tenant(
    admin: &Client,
    id: Uuid,
    placement: &str,
    schema: Option<&str>,
    db: Option<&str>,
) {
    admin
        .execute(
            "INSERT INTO tenants (id, name, placement, schema_name, database_key) VALUES ($1, 'test', $2, $3, $4)",
            &[&id, &placement, &schema, &db],
        )
        .await
        .expect("tenant row");
}

/// Seeds the org tree closure of a tenant into `schema` on `data` (the database that holds its rows).
pub(crate) async fn seed_tenant(data: &Client, schema: &str) -> TenantFx {
    let id = TenantId(Uuid::new_v4());
    let org = Org {
        net: Uuid::new_v4(),
        regions: (0..3).map(|_| Uuid::new_v4()).collect(),
        sites: (0..3)
            .map(|_| (0..4).map(|_| Uuid::new_v4()).collect())
            .collect(),
    };
    let ins = format!(
        "INSERT INTO {schema}.org_closure (tenant_id, ancestor, descendant) VALUES ($1, $2, $3)"
    );
    for n in org.all_nodes() {
        for a in org.ancestors(n) {
            data.execute(&ins, &[&id.0, &a, &n])
                .await
                .expect("closure row");
        }
    }
    // The units themselves, so a `ref: org_unit` (a site, a membership's unit) finds them (G-PCA2-9b).
    let unit = format!(
        "INSERT INTO {schema}.org_units (tenant_id, id, parent_id, kind, name) VALUES ($1, $2, $3, $4, 'unit') \
         ON CONFLICT (tenant_id, id) DO NOTHING"
    );
    let mut units = vec![(org.net, None, "network")];
    for (r, sites) in org.regions.iter().zip(&org.sites) {
        units.push((*r, Some(org.net), "region"));
        units.extend(sites.iter().map(|s| (*s, Some(*r), "site")));
    }
    for (u, parent, kind) in units {
        data.execute(&unit, &[&id.0, &u, &parent, &kind])
            .await
            .expect("org unit row");
    }
    TenantFx {
        id,
        org,
        tutors: (0..20).map(|_| Uuid::new_v4()).collect(),
        children: (0..60).map(|_| Uuid::new_v4()).collect(),
    }
}

pub(crate) struct Occ {
    pub site: Uuid,
    pub provider: Uuid,
    pub beneficiary: Uuid,
    pub substitute: Option<Uuid>,
    pub status: &'static str,
    pub starts_at: i64,
}

/// Inserts as the owner (bypasses RLS), returns the id.
pub(crate) async fn insert_occ(data: &Client, schema: &str, t: TenantId, o: &Occ) -> Uuid {
    let id = Uuid::new_v4();
    let sql = format!(
        "INSERT INTO {schema}.occurrences (tenant_id, id, site_id, provider_id, beneficiary_id, substitute_id, status, title, starts_at, ends_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, 'seeded', to_timestamp($8::bigint), to_timestamp($8::bigint + 3600))"
    );
    data.execute(
        &sql,
        &[
            &t.0,
            &id,
            &o.site,
            &o.provider,
            &o.beneficiary,
            &o.substitute,
            &o.status,
            &o.starts_at,
        ],
    )
    .await
    .expect("insert occurrence");
    id
}

/// The stored version of a record (`version`, GT13), read as the admin.
pub(crate) async fn version_of(data: &Client, table: &str, id: Uuid) -> i64 {
    data.query_one(
        &format!("SELECT version FROM {table} WHERE id = $1"),
        &[&id],
    )
    .await
    .unwrap()
    .get(0)
}

/// `fields` computed from the record at `version`.
pub(crate) fn at_version(mut fields: kernel_api::Record, version: i64) -> kernel_api::Record {
    fields.insert(
        manifest::VERSION.to_string(),
        kernel_api::Value::Int(version),
    );
    fields
}
