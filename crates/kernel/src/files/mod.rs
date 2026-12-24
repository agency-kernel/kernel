//! Files on records (ADR 031): the bytes in the kernel table `files` (under RLS like every tenant table), the
//! metadata in the record's `file` field. A put is an update of that field through the record update path
//! (`s_update_as`): the record's `edit`, the field among its update fields, its read-only states, locks and trail.
//! A delete is the same update, to null. A get is a read of the field: the record's `view`, and its masks, so an
//! internal field's file needs `view_internal`. A record the caller may not see, a masked field or a field without a
//! file is `NotFound`, the same answer as a record that does not exist.
mod sniff;

use kernel_api::{
    ConfigKey, FileAt, FileMeta, Files, PortResult, Reason, Record, RequestCtx, StoredFile, Value,
    settings,
};

use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

/// The largest file one upload may hold; a field's `file.max_mb` only lowers it.
const MAX_BYTES: ConfigKey = ConfigKey("files.max_bytes");
/// All the file bytes one tenant may store (ADR 031 decision 3).
const TENANT_MAX_BYTES: ConfigKey = ConfigKey("files.tenant_max_bytes");

const TABLE: &str = "files";
const DELETE: &str =
    "DELETE FROM files WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND field = $4";
// One tenant's puts in turn (ADR 031 decision 3): held to the end of the unit of work, after the record's row lock,
// so two puts that each fit cannot both pass the tenant's total.
const LOCK: &str =
    "SELECT pg_advisory_xact_lock(hashtextextended('kernel.files.' || $1::uuid::text, 0))";
// The tenant's stored bytes, less the field's own file (a replace counts only the new one).
const USED: &str = "SELECT COALESCE(sum(size), 0)::int8 FROM files \
     WHERE tenant_id = $1 AND NOT (entity = $2 AND record_id = $3 AND field = $4)";
// The bytes the field's metadata names: a row of another digest is not this field's file.
const SELECT: &str = "SELECT bytes FROM files \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND field = $4 AND sha256 = $5";
const INSERT: &str = "INSERT INTO files (tenant_id, entity, record_id, field, id, size, sha256, bytes) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";

fn refused(code: &str, at: &FileAt) -> KernelError {
    KernelError::Invalid(Reason::new(code).with("field", at.field.as_str()))
}

/// The field's declaration: a `file` field of an entity the caller may reach through the records port.
fn file_field<'a>(
    k: &'a Kernel,
    at: &FileAt,
) -> Result<(&'a Table, &'a manifest::FileDecl), KernelError> {
    let t = k.exposed(&at.entity)?;
    let d = t
        .files
        .get(at.field.as_str())
        .ok_or_else(|| refused("field.not_a_file", at))?;
    Ok((t, d))
}

/// What the record's field holds, read as the caller reads it: `None` when it holds no file, or is masked.
fn meta_of(rec: &Record, at: &FileAt) -> Option<FileMeta> {
    let Some(Value::Json(j)) = rec.get(at.field.as_str()) else {
        return None;
    };
    Some(FileMeta {
        name: j.get("name")?.as_str()?.to_string(),
        kind: j.get("type")?.as_str()?.to_string(),
        size: j.get("size")?.as_i64()?,
        sha256: j.get("sha256")?.as_str()?.to_string(),
    })
}

/// The bytes row's key: tenant, entity, record and field.
fn key(at: &FileAt, ctx: &RequestCtx) -> Vec<Param> {
    vec![
        Param::Uuid(ctx.tenant.0),
        Param::Text(at.entity.clone()),
        Param::Uuid(at.id.0),
        Param::Text(at.field.clone()),
    ]
}

impl Kernel {
    /// Writes the field's metadata through the record update path, then the bytes row: only once the update was
    /// allowed, and in its unit of work, so the old bytes go as the new ones come.
    async fn s_file_put(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        at: &FileAt,
        meta: &FileMeta,
        bytes: &[u8],
        tenant_max: i64,
    ) -> Result<(), KernelError> {
        let rec = self.s_get(s, ctx, &at.entity, at.id).await?;
        let version = rec.get(manifest::VERSION).cloned().unwrap_or(Value::Null);
        let json = serde_json::json!({
            "name": meta.name, "type": meta.kind, "size": meta.size, "sha256": meta.sha256,
        });
        let fields = Record::from([(manifest::VERSION.to_string(), version)]);
        let port = Record::from([(at.field.clone(), Value::Json(json))]);
        self.s_update_as(s, ctx, &at.entity, at.id, fields, port)
            .await?;
        let files = self.internal(TABLE)?;
        let row = key(at, ctx);
        let lock = Built {
            sql: LOCK.into(),
            params: vec![Param::Uuid(ctx.tenant.0)],
        };
        s.tx.query(&lock).await?;
        let used = Built {
            sql: USED.into(),
            params: row.clone(),
        };
        let used: i64 = s.tx.query(&used).await?.first().map_or(0, |r| r.get(0));
        if used.saturating_add(meta.size) > tenant_max {
            return Err(KernelError::Refused(
                Reason::new("file.tenant_full").with("max", tenant_max),
            ));
        }
        let del = Built {
            sql: DELETE.into(),
            params: row.clone(),
        };
        s.tx.write(&del, files).await?;
        let mut params = row;
        params.extend([
            Param::Uuid(uuid::Uuid::now_v7()),
            Param::Int8(meta.size),
            Param::Text(meta.sha256.clone()),
            Param::Bytes(bytes.to_vec()),
        ]);
        let ins = Built {
            sql: INSERT.into(),
            params,
        };
        s.tx.write(&ins, files).await?;
        Ok(())
    }
}

impl Kernel {
    /// The field's file as the caller reads the record: its masks hide an internal field's metadata, and with it
    /// the file.
    async fn s_file_get(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        at: &FileAt,
    ) -> Result<StoredFile, KernelError> {
        let rec = self.s_get(s, ctx, &at.entity, at.id).await?;
        let meta = meta_of(&rec, at).ok_or(KernelError::NotFound)?;
        let mut params = key(at, ctx);
        params.push(Param::Text(meta.sha256.clone()));
        let q = Built {
            sql: SELECT.into(),
            params,
        };
        let row = s.tx.query(&q).await?.into_iter().next();
        let bytes = row.ok_or(KernelError::NotFound)?.get(0);
        Ok(StoredFile { meta, bytes })
    }

    /// Sets the field to null through the record update path, then removes the bytes row in its unit of work.
    async fn s_file_delete(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        at: &FileAt,
    ) -> Result<(), KernelError> {
        let rec = self.s_get(s, ctx, &at.entity, at.id).await?;
        meta_of(&rec, at).ok_or(KernelError::NotFound)?;
        let version = rec.get(manifest::VERSION).cloned().unwrap_or(Value::Null);
        let fields = Record::from([(manifest::VERSION.to_string(), version)]);
        let port = Record::from([(at.field.clone(), Value::Null)]);
        self.s_update_as(s, ctx, &at.entity, at.id, fields, port)
            .await?;
        let del = Built {
            sql: DELETE.into(),
            params: key(at, ctx),
        };
        s.tx.write(&del, self.internal(TABLE)?).await?;
        Ok(())
    }
}

impl Files for Kernel {
    async fn put_file(
        &self,
        ctx: &RequestCtx,
        at: &FileAt,
        name: &str,
        bytes: Vec<u8>,
    ) -> PortResult<FileMeta> {
        let (_, decl) = file_field(self, at)?;
        let mut max = settings::int(self, ctx, MAX_BYTES).await?;
        if let Some(mb) = decl.max_mb {
            max = max.min(i64::from(mb) << 20);
        }
        let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
        if size > max {
            return Err(
                KernelError::Invalid(Reason::new("file.too_large").with("max", max)).into(),
            );
        }
        let kind =
            sniff::kind_of(&bytes, &decl.types).ok_or_else(|| refused("file.type_refused", at))?;
        let meta = FileMeta {
            // Capped like every label a screen shows (`screens.label_max_length`).
            name: sniff::display_name(name, self.limits.overlay.label_chars),
            kind: sniff::kind_name(kind).to_string(),
            size,
            sha256: <sha2::Sha256 as sha2::Digest>::digest(&bytes)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
        };
        let tenant_max = settings::int(self, ctx, TENANT_MAX_BYTES).await?;
        unit!(self, ctx, true, |s| self
            .s_file_put(s, ctx, at, &meta, &bytes, tenant_max)
            .await)?;
        Ok(meta)
    }

    async fn get_file(&self, ctx: &RequestCtx, at: &FileAt) -> PortResult<StoredFile> {
        file_field(self, at)?;
        let s = self.open(ctx, false).await?;
        let r = self.s_file_get(&s, ctx, at).await;
        Ok(self.finish(s, r).await?)
    }

    async fn delete_file(&self, ctx: &RequestCtx, at: &FileAt) -> PortResult<()> {
        file_field(self, at)?;
        unit!(self, ctx, true, |s| self.s_file_delete(s, ctx, at).await)?;
        Ok(())
    }
}
