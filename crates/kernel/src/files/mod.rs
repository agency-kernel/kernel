//! Files on records (ADR 031): the bytes in the kernel table `files` (under RLS like every tenant table), the
//! metadata in the record's `file` field. A put is an update of that field through the record update path
//! (`s_update_as`): the record's `edit`, the field among its update fields, its read-only states, locks and trail.
//! A record the caller may not see is `NotFound`, the same answer as one that does not exist.
mod sniff;

use kernel_api::{
    ConfigKey, FileAt, FileMeta, Files, PortResult, Reason, Record, RequestCtx, Value, settings,
};

use crate::catalog::Table;
use crate::db::Param;
use crate::query::Built;
use crate::session::{CONTENDED_RETRIES, Session, unit};
use crate::{Kernel, KernelError};

/// The largest file one upload may hold; a field's `file.max_mb` only lowers it.
const MAX_BYTES: ConfigKey = ConfigKey("files.max_bytes");

const TABLE: &str = "files";
const DELETE: &str =
    "DELETE FROM files WHERE tenant_id = $1 AND entity = $2 AND record_id = $3 AND field = $4";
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
        unit!(self, ctx, true, |s| self
            .s_file_put(s, ctx, at, &meta, &bytes)
            .await)?;
        Ok(meta)
    }
}
