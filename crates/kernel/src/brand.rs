//! An agency's own logos and tab icon (`brand.pictures`, docs/ui-config.md). A picture is uploaded first, seen by
//! nobody but those who see the settings, then named by its digest in the setting: so a change of logo is drafted,
//! published and restored like any setting, and a version always finds its pictures again. The bytes are kept with the
//! tenant's files (ADR 031): the same table, total and row-level security. A picture is a PNG, JPEG or WebP by its
//! content, never an active type.
use std::collections::BTreeSet;

use chrono::TimeDelta;
use kernel_api::{Cause, ConfigKey, PortResult, Reason, RequestCtx, TenantId, settings};
use manifest::FileKind;
use manifest::theme::Pictures;

use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::files::{TENANT_MAX_BYTES, sha256, sniff};
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

const PICTURES: ConfigKey = ConfigKey("brand.pictures");
const MAX_BYTES: ConfigKey = ConfigKey("brand.picture_max_bytes");
const UNUSED_DAYS: ConfigKey = ConfigKey("brand.unused_picture_days");
const KINDS: [FileKind; 3] = [FileKind::Png, FileKind::Jpeg, FileKind::Webp];

/// The owner of a picture's row in `files`, where a record's file has its entity and field: no entity is named so
/// (an entity's name has no dot).
const OWNER: &str = "brand.pictures";
const FIELD: &str = "picture";
const USED: &str = "SELECT COALESCE(sum(size), 0)::int8 FROM files WHERE tenant_id = $1";
const HAS: &str =
    "SELECT sha256 FROM files WHERE tenant_id = $1 AND entity = $2 AND sha256 = ANY($3)";
const READ: &str =
    "SELECT sha256, bytes FROM files WHERE tenant_id = $1 AND entity = $2 AND sha256 = ANY($3)";
const INSERT: &str = "INSERT INTO files (tenant_id, entity, record_id, field, id, size, sha256, bytes) \
     VALUES ($1, $2, $3, $4, $3, $5, $6, $7)";
// Uploaded before a day (the time is in the id) and named by nothing: not the published value, the draft or a version
// that can be restored.
const PRUNE: &str = "DELETE FROM files f WHERE f.tenant_id = $1 AND f.entity = $2 AND f.id < $3 \
     AND NOT EXISTS (SELECT 1 FROM config_values v WHERE v.tenant_id = $1 AND strpos(v.value::text, f.sha256) > 0) \
     AND NOT EXISTS (SELECT 1 FROM config_drafts d WHERE d.tenant_id = $1 AND strpos(d.changes::text, f.sha256) > 0) \
     AND NOT EXISTS (SELECT 1 FROM config_snapshots n WHERE n.tenant_id = $1 AND strpos(n.overlay::text, f.sha256) > 0)";

const REPLACED: &str = "DELETE FROM files WHERE tenant_id = $1 AND entity = $2 AND sha256 = $3";

/// The platform's and the agency's limits, as they are at the upload.
struct Limits {
    max: i64,
    total: i64,
    days: i64,
}

/// A picture as uploaded.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    pub sha256: String,
    pub kind: FileKind,
    pub bytes: Vec<u8>,
}

impl Kernel {
    /// Keeps a picture for `brand.pictures`; the same one twice is one, uploaded now. Whoever may set the setting may
    /// upload.
    pub async fn put_picture(&self, ctx: &RequestCtx, bytes: Vec<u8>) -> PortResult<Picture> {
        let limits = Limits {
            max: settings::int(self, ctx, MAX_BYTES).await?,
            total: settings::int(self, ctx, TENANT_MAX_BYTES).await?,
            days: settings::int(self, ctx, UNUSED_DAYS).await?,
        };
        let (sha256, kind) = unit!(self, ctx, true, |s| self
            .s_picture_put(s, ctx, &bytes, &limits)
            .await)?;
        Ok(Picture {
            sha256,
            kind,
            bytes,
        })
    }

    async fn s_picture_put(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        bytes: &[u8],
        limits: &Limits,
    ) -> Result<(String, FileKind), KernelError> {
        if !self.settings_allowed(s, ctx, "edit")? {
            return Err(KernelError::Forbidden);
        }
        self.require_tenant_wide(s, ctx).await?;
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        if size > limits.max {
            let large = Reason::new("file.too_large").with("max", limits.max);
            return Err(KernelError::Invalid(large));
        }
        let Some(kind) = sniff::kind_of(bytes, &KINDS) else {
            let other = Reason::new("file.type_refused").with("field", PICTURES.0);
            return Err(KernelError::Invalid(other));
        };
        let sha = sha256(bytes);
        crate::files::lock(&s.tx, ctx.tenant).await?;
        let files = self.internal("files")?;
        let now = self.clock.now(ctx.tenant);
        let with = |sql: &str, more: Vec<Param>| {
            let owner = [Param::Uuid(ctx.tenant.0), Param::Text(OWNER.into())];
            Built {
                sql: sql.into(),
                params: owner.into_iter().chain(more).collect(),
            }
        };
        let old = Param::Uuid(id_at(now - TimeDelta::days(limits.days)));
        s.tx.write(&with(PRUNE, vec![old]), files).await?;
        // Its days begin again.
        let again = with(REPLACED, vec![Param::Text(sha.clone())]);
        s.tx.write(&again, files).await?;
        let used = Built {
            sql: USED.into(),
            params: vec![Param::Uuid(ctx.tenant.0)],
        };
        let used: i64 = s.tx.query(&used).await?.first().map_or(0, |r| r.get(0));
        if used.saturating_add(size) > limits.total {
            let full = Reason::new("file.tenant_full").with("max", limits.total);
            return Err(KernelError::Refused(full));
        }
        let new = vec![
            Param::Uuid(id_at(now)),
            Param::Text(FIELD.into()),
            Param::Int8(size),
            Param::Text(sha.clone()),
            Param::Bytes(bytes.to_vec()),
        ];
        s.tx.write(&with(INSERT, new), files).await?;
        Ok((sha, kind))
    }

    /// An uploaded picture, published or not, for whoever may see the settings.
    pub async fn picture(&self, ctx: &RequestCtx, sha256: &str) -> PortResult<Picture> {
        let s = self.open(ctx, false).await?;
        let r = async {
            if !self.settings_allowed(&s, ctx, "view")? {
                return Err(KernelError::Forbidden);
            }
            let one = BTreeSet::from([sha256.to_string()]);
            let found = read(&s.tx, ctx.tenant, &one).await?.pop();
            found.ok_or(KernelError::NotFound)
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// What the agency published in `brand.pictures`, with the pictures it names: anyone may see these.
    pub async fn published_pictures(
        &self,
        tenant: TenantId,
    ) -> PortResult<(Pictures, Vec<Picture>)> {
        let ctx = RequestCtx::system(tenant, Cause::Flow);
        let s = self.open(&ctx, false).await?;
        let r = async {
            let v = self.setting_in_str(&s.tx, tenant, PICTURES.0).await?;
            let own = Pictures::of(&v).unwrap_or_default();
            let pictures = read(&s.tx, tenant, &own.named()).await?;
            Ok((own, pictures))
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// The logo the agency published for a place and scheme; no other picture is read.
    pub async fn published_logo(
        &self,
        tenant: TenantId,
        place: &str,
        scheme: &str,
    ) -> PortResult<Option<Picture>> {
        let ctx = RequestCtx::system(tenant, Cause::Flow);
        let s = self.open(&ctx, false).await?;
        let r = async {
            let v = self.setting_in_str(&s.tx, tenant, PICTURES.0).await?;
            let own = Pictures::of(&v).unwrap_or_default();
            let Some(sha) = own.logo(place, scheme) else {
                return Ok(None);
            };
            let one = BTreeSet::from([sha.clone()]);
            Ok(read(&s.tx, tenant, &one).await?.pop())
        }
        .await;
        Ok(self.finish(s, r).await?)
    }

    /// Refuses a value of `brand.pictures` that names a picture the agency never uploaded, or no longer has. Asked in
    /// the unit of work of the change, in turn with the uploads, which take unused pictures away.
    pub(crate) async fn check_pictures(
        &self,
        tx: &TenantTx,
        tenant: TenantId,
        changes: &std::collections::BTreeMap<String, Option<serde_json::Value>>,
    ) -> Result<(), KernelError> {
        let Some(Some(v)) = changes.get(PICTURES.0) else {
            return Ok(());
        };
        let own = Pictures::of(v).unwrap_or_default();
        crate::files::lock(tx, tenant).await?;
        match missing(tx, tenant, &own.named()).await? {
            Some(sha) => Err(KernelError::Invalid(
                Reason::new("brand.picture_unknown").with("picture", sha),
            )),
            None => Ok(()),
        }
    }
}

/// An id of that moment: greater than every id made before it.
fn id_at(t: chrono::DateTime<chrono::Utc>) -> uuid::Uuid {
    let secs = u64::try_from(t.timestamp()).unwrap_or_default();
    let at = uuid::Timestamp::from_unix(uuid::NoContext, secs, t.timestamp_subsec_nanos());
    uuid::Uuid::new_v7(at)
}

fn rows(sql: &str, tenant: TenantId, named: &BTreeSet<String>) -> Built {
    Built {
        sql: sql.into(),
        params: vec![
            Param::Uuid(tenant.0),
            Param::Text(OWNER.into()),
            Param::TextArray(named.iter().cloned().collect()),
        ],
    }
}

/// The first of `named` the tenant has no picture for.
async fn missing(
    tx: &TenantTx,
    tenant: TenantId,
    named: &BTreeSet<String>,
) -> Result<Option<String>, KernelError> {
    let has = tx.query(&rows(HAS, tenant, named)).await?;
    let has: BTreeSet<String> = has.iter().map(|r| r.get(0)).collect();
    Ok(named.difference(&has).next().cloned())
}

async fn read(
    tx: &TenantTx,
    tenant: TenantId,
    named: &BTreeSet<String>,
) -> Result<Vec<Picture>, KernelError> {
    let found = tx.query(&rows(READ, tenant, named)).await?;
    let picture = |r: &tokio_postgres::Row| {
        let bytes: Vec<u8> = r.get(1);
        Some(Picture {
            sha256: r.get(0),
            kind: sniff::kind_of(&bytes, &KINDS)?,
            bytes,
        })
    };
    Ok(found.iter().filter_map(picture).collect())
}
