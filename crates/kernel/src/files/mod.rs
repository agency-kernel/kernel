//! Files on records (ADR 031): the bytes in the kernel table `files` (under RLS like every tenant table), the
//! metadata in the record's `file` field. A put is an update of that field through the record update path
//! (`s_update_as`): the record's `edit`, the field among its update fields, its read-only states, locks and trail.
//! A delete is the same update, to null; a command that empties the field (`clears_files`) deletes the bytes with it. A get is a read of the field: the record's `view`, and its masks, so an
//! internal field's file needs `view_internal`. A record the caller may not see, a masked field or a field without a
//! file is `NotFound`, the same answer as a record that does not exist. A field written once (`file.once`) takes its
//! first upload and no other: a second put and every delete are refused (`file.written_once`), and no command clears
//! it (refused at load). On a table whose update is a module's (`update.module_only`) the port writes nothing
//! (`record.module_only`): the module puts the file in its batch.
pub(crate) mod sniff;

use chrono::{DateTime, Utc};
use kernel_api::{
    ConfigKey, FileAt, FileMeta, Files, PortResult, Reason, Record, RecordId, RequestCtx,
    StoredFile, TenantId, Value, settings,
};
use manifest::CommandDecl;

use crate::catalog::Table;
use crate::db::Param;
use crate::db::tx::TenantTx;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

/// The largest file one upload may hold; a field's `file.max_mb` only lowers it.
const MAX_BYTES: ConfigKey = ConfigKey("files.max_bytes");
/// All the file bytes one tenant may store (ADR 031 decision 3).
pub(crate) const TENANT_MAX_BYTES: ConfigKey = ConfigKey("files.tenant_max_bytes");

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
// Whether the field holds bytes at all, whatever the caller's masks show (a field written once).
const HELD: &str =
    "SELECT 1 FROM files WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND field = $4";
// The bytes the field's metadata names: a row of another digest is not this field's file.
const SELECT: &str = "SELECT bytes FROM files \
     WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND field = $4 AND sha256 = $5";
const INSERT: &str = "INSERT INTO files (tenant_id, entity, record_id, field, id, size, sha256, bytes) \
     VALUES ($1, $2, $3, $4, $5, $6, $7, $8)";

/// Whether `column` holds the time a file of `t` was uploaded (`file.stamp`).
pub(crate) fn is_stamp(t: &Table, column: &str) -> bool {
    (t.files.values()).any(|d| d.stamp.as_deref() == Some(column))
}

/// The upload times a write of the files `port` sets: `now` with a file, nothing without one.
pub(crate) fn stamps(t: &Table, port: &Record, now: DateTime<Utc>) -> Record {
    let at = |v: &Value| match v {
        Value::Null => Value::Null,
        _ => Value::Time(now),
    };
    (port.iter())
        .filter_map(|(f, v)| Some((t.files.get(f.as_str())?.stamp.clone()?, at(v))))
        .collect()
}

/// The fields a write names to the automations: the caller's, a port's files and their upload times.
pub(crate) fn touched(t: &Table, fields: &Record, port: &Record) -> Vec<String> {
    let stamps = (port.keys()).filter_map(|f| t.files.get(f.as_str())?.stamp.clone());
    (fields.keys().chain(port.keys()).cloned())
        .chain(stamps)
        .collect()
}

/// The files a command empties (`clears_files`), as the values of its write.
pub(crate) fn cleared(c: &CommandDecl) -> Record {
    (c.clears_files.iter())
        .map(|f| (f.clone(), Value::Null))
        .collect()
}

fn refused(code: &str, at: &FileAt) -> KernelError {
    KernelError::Invalid(Reason::new(code).with("field", at.field.as_str()))
}

/// What a put must keep to: the tenant's total, and whether the field takes its first file only (`file.once`).
#[derive(Clone, Copy)]
struct PutRule {
    tenant_max: i64,
    once: bool,
}

/// A field written once holds its file for good (409, whoever asks).
/// The files port is a generic path: on a table whose update is a module's (`update.module_only`) it writes nothing,
/// as the records edge and a bulk update refuse it (`record.module_only`). The module writes such a file in its own
/// unit of work ([`kernel_api::Write::File`]). Refused from the declaration alone, before any read.
fn generic_write(t: &Table) -> Result<(), KernelError> {
    if t.update_module_only {
        return Err(KernelError::Refused(
            Reason::new("record.module_only").with("entity", t.name),
        ));
    }
    Ok(())
}

fn written_once(at: &FileAt) -> KernelError {
    KernelError::Refused(Reason::new("file.written_once").with("field", at.field.as_str()))
}

/// The digest a file is known by.
pub(crate) fn sha256(bytes: &[u8]) -> String {
    let digest = <sha2::Sha256 as sha2::Digest>::digest(bytes);
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

/// Takes the tenant's turn to write files, until the end of the unit of work.
pub(crate) async fn lock(tx: &TenantTx, tenant: TenantId) -> Result<(), KernelError> {
    let lock = Built {
        sql: LOCK.into(),
        params: vec![Param::Uuid(tenant.0)],
    };
    tx.query(&lock).await?;
    Ok(())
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
        rule: PutRule,
    ) -> Result<(), KernelError> {
        let PutRule { tenant_max, once } = rule;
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
        // Asked only after the update: a caller who may not see or edit the record gets its 404 or 403 whether a file
        // is there or not. Of two first puts, the update's version check sends the second back; a later one finds
        // the first's bytes, so a field written once never takes two.
        if once {
            let held = Built {
                sql: HELD.into(),
                params: row.clone(),
            };
            if !s.tx.query(&held).await?.is_empty() {
                return Err(written_once(at));
            }
        }
        lock(&s.tx, ctx.tenant).await?;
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
        self.drop_bytes(s, ctx, at).await
    }

    /// Deletes the bytes at `at`, once the record's write emptied the field.
    async fn drop_bytes(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        at: &FileAt,
    ) -> Result<(), KernelError> {
        let del = Built {
            sql: DELETE.into(),
            params: key(at, ctx),
        };
        s.tx.write(&del, self.internal(TABLE)?).await?;
        Ok(())
    }
}

impl Kernel {
    /// Deletes the bytes of the fields `gone` a command emptied, in its unit of work, after its checks.
    pub(crate) async fn drop_files(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        t: &Table,
        id: RecordId,
        gone: &Record,
    ) -> Result<(), KernelError> {
        for field in gone.keys() {
            let at = FileAt {
                entity: t.name.to_string(),
                id,
                field: field.clone(),
            };
            self.drop_bytes(s, ctx, &at).await?;
        }
        Ok(())
    }
}

/// What a put is held to, from the tenant's settings: the largest file one upload may hold, and the tenant's total.
struct Limits {
    max: i64,
    tenant_max: i64,
}

/// A put's checks before any write: the field's declaration, its size (`file.max_mb` only lowers the tenant's
/// largest), its type told by the content. The same for a put on its own and for one in a batch.
fn prepare(
    k: &Kernel,
    at: &FileAt,
    name: &str,
    bytes: &[u8],
    limits: Limits,
) -> Result<(FileMeta, PutRule), KernelError> {
    let (_, decl) = file_field(k, at)?;
    let mut max = limits.max;
    if let Some(mb) = decl.max_mb {
        max = max.min(i64::from(mb) << 20);
    }
    let size = i64::try_from(bytes.len()).unwrap_or(i64::MAX);
    if size > max {
        return Err(KernelError::Invalid(
            Reason::new("file.too_large").with("max", max),
        ));
    }
    let kind =
        sniff::kind_of(bytes, &decl.types).ok_or_else(|| refused("file.type_refused", at))?;
    let meta = FileMeta {
        // Capped like every label a screen shows (`screens.label_max_length`).
        name: sniff::display_name(name, k.limits.overlay.label_chars),
        kind: sniff::kind_name(kind).to_string(),
        size,
        sha256: sha256(bytes),
    };
    let rule = PutRule {
        tenant_max: limits.tenant_max,
        once: decl.once,
    };
    Ok((meta, rule))
}

impl Kernel {
    /// A file a batch writes ([`kernel_api::Write::File`]): a put with every check of [`Files::put_file`], in the
    /// batch's unit of work, so the file commits with the batch's records or not at all. The settings are read in that
    /// unit's transaction: a job's unit holds rows a second connection could wait on.
    pub(crate) async fn s_put_file(
        &self,
        s: &Session,
        ctx: &RequestCtx,
        at: &FileAt,
        name: &str,
        bytes: &[u8],
    ) -> Result<FileMeta, KernelError> {
        let int = |v: serde_json::Value, key: ConfigKey| {
            v.as_i64()
                .ok_or_else(|| KernelError::Db(format!("config {}: not an integer", key.0)))
        };
        let limits = Limits {
            max: int(
                self.setting_in(&s.tx, ctx.tenant, MAX_BYTES).await?,
                MAX_BYTES,
            )?,
            tenant_max: int(
                self.setting_in(&s.tx, ctx.tenant, TENANT_MAX_BYTES).await?,
                TENANT_MAX_BYTES,
            )?,
        };
        let (meta, rule) = prepare(self, at, name, bytes, limits)?;
        self.s_file_put(s, ctx, at, &meta, bytes, rule).await?;
        Ok(meta)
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
        generic_write(file_field(self, at)?.0)?;
        let limits = Limits {
            max: settings::int(self, ctx, MAX_BYTES).await?,
            tenant_max: settings::int(self, ctx, TENANT_MAX_BYTES).await?,
        };
        let (meta, rule) = prepare(self, at, name, &bytes, limits)?;
        unit!(self, ctx, true, |s| self
            .s_file_put(s, ctx, at, &meta, &bytes, rule)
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
        // Refused from the declaration alone, before any read: the answer tells nothing about the record.
        let (t, decl) = file_field(self, at)?;
        generic_write(t)?;
        if decl.once {
            return Err(written_once(at).into());
        }
        unit!(self, ctx, true, |s| self.s_file_delete(s, ctx, at).await)?;
        Ok(())
    }
}
