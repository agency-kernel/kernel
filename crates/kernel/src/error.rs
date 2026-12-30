//! The kernel's error type, its mapping to port errors, and the driver error mapping.
use kernel_api::{PortError, Reason};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KernelError {
    #[error("not found")]
    NotFound,
    #[error("forbidden")]
    Forbidden,
    #[error("invalid: {0}")]
    Invalid(Reason),
    #[error("refused: {0}")]
    Refused(Reason),
    #[error("unavailable: {0}")]
    Unavailable(Reason),
    #[error("unknown tenant")]
    UnknownTenant,
    /// A residual shape the translator does not know. Always denies.
    #[error("access shape not supported: {0}")]
    AccessShape(String),
    #[error("configuration: {0}")]
    Config(String),
    #[error("database: {0}")]
    Db(String),
    /// Postgres aborted the transaction to let a concurrent one through (deadlock 40P01, serialization failure
    /// 40001). Nothing of it stayed, so the unit of work may run again (rule R2).
    #[error("contended: {0}")]
    Contended(String),
}

impl From<KernelError> for PortError {
    fn from(e: KernelError) -> Self {
        match e {
            KernelError::NotFound => PortError::NotFound,
            // Fail closed: an untranslatable rule or an unknown tenant is a refusal, never an empty filter.
            KernelError::Forbidden | KernelError::AccessShape(_) | KernelError::UnknownTenant => {
                PortError::Forbidden
            }
            KernelError::Invalid(r) => PortError::Invalid(r),
            KernelError::Refused(r) => PortError::Refused(r),
            KernelError::Unavailable(r) => PortError::Unavailable(r),
            KernelError::Config(m) | KernelError::Db(m) => PortError::Internal(m),
            // Declared, retryable 409: the caller may send the same request again.
            KernelError::Contended(_) => PortError::Refused(Reason::new(CONTENDED)),
        }
    }
}

/// Reason of a unit of work Postgres aborted twice for a concurrent one (deadlock or serialization failure).
pub(crate) const CONTENDED: &str = "write.contended";

pub(crate) fn refused(code: &str) -> Reason {
    Reason::new(code)
}

/// Maps driver errors without exposing the driver's error type in the public API.
pub(crate) trait DbResult<T> {
    fn db(self) -> Result<T, KernelError>;
}

/// Whether Postgres refused a NUL, which it stores neither in a text nor in jsonb. Each of the two codes covers other
/// faults of an encoding too, which are the server's (a database that is not UTF-8): only the character tells them
/// apart, and it is the same in every language of the messages.
fn is_null_character(e: &tokio_postgres::error::DbError) -> bool {
    use tokio_postgres::error::SqlState;
    let c = e.code();
    (*c == SqlState::CHARACTER_NOT_IN_REPERTOIRE && e.message().ends_with(": 0x00"))
        || (*c == SqlState::UNTRANSLATABLE_CHARACTER
            && e.detail().is_some_and(|d| d.contains("\\u0000")))
}

impl<T> DbResult<T> for Result<T, tokio_postgres::Error> {
    fn db(self) -> Result<T, KernelError> {
        use tokio_postgres::error::SqlState;
        self.map_err(|e| match e.code() {
            Some(c) if *c == SqlState::NOT_NULL_VIOLATION || *c == SqlState::CHECK_VIOLATION => {
                let d = e.as_db_error();
                KernelError::Invalid(
                    Reason::new("record.constraint").with(
                        "field",
                        d.and_then(|d| d.column().or(d.constraint()))
                            .unwrap_or_default(),
                    ),
                )
            }
            Some(c) if *c == SqlState::UNIQUE_VIOLATION => {
                KernelError::Refused(Reason::new("record.duplicate"))
            }
            // Wherever the text was: a field, a filter, a search or a stored document.
            Some(_) if e.as_db_error().is_some_and(is_null_character) => {
                KernelError::Invalid(Reason::new("text.null_character"))
            }
            // RLS `WITH CHECK` failure or missing grant.
            Some(c) if *c == SqlState::INSUFFICIENT_PRIVILEGE => KernelError::Forbidden,
            Some(c) if *c == SqlState::READ_ONLY_SQL_TRANSACTION => {
                KernelError::Unavailable(Reason::new("tenant.read_only"))
            }
            Some(c)
                if *c == SqlState::T_R_DEADLOCK_DETECTED
                    || *c == SqlState::T_R_SERIALIZATION_FAILURE =>
            {
                KernelError::Contended(e.to_string())
            }
            _ => KernelError::Db(e.to_string()),
        })
    }
}
