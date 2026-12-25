//! One small read of every tenant for the operators' lists. A database that fails, or that takes the connection and
//! never answers, costs its own tenants their answer and nobody else's, and a bounded wait.
use std::collections::BTreeMap;
use std::time::Duration;

use futures_util::StreamExt;
use kernel_api::TenantId;

use super::tenants::TenantItem;
use crate::{Kernel, KernelError};

/// How long one tenant's read may take, the wait for a connection included.
const WAIT: Duration = Duration::from_secs(2);
/// After this many reads in a row without an answer the database counts as down: its other tenants are not waited for.
const DOWN_AFTER: u32 = 2;
/// Databases read at once. Each uses one connection: its tenants are read in turn.
const DATABASES: usize = 8;

impl Kernel {
    /// Every tenant, in the list's order, with what `read` answers for it, or why there is no answer.
    pub(super) async fn across_tenants<T, F>(
        &self,
        read: impl Fn(TenantId) -> F,
    ) -> Result<Vec<(TenantItem, Result<T, KernelError>)>, KernelError>
    where
        F: Future<Output = Result<T, KernelError>>,
    {
        self.router.refresh().await?;
        let tenants = self.tenant_items().await?;
        let mut databases: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut out: Vec<Result<T, KernelError>> = vec![];
        for (i, t) in tenants.iter().enumerate() {
            // A tenant whose database this server has no address for has no answer either.
            out.push(match self.router.route(TenantId(t.id)).await {
                Ok((_, place)) => {
                    let key = place.pool_key().to_string();
                    databases.entry(key).or_default().push(i);
                    Err(KernelError::Db("its database was silent before".into()))
                }
                Err(e) => Err(e),
            });
        }
        let of_one = databases.into_values().map(|of| {
            let of: Vec<_> = of.into_iter().map(|i| (i, tenants[i].id)).collect();
            in_turn(of, &read)
        });
        let mut done = futures_util::stream::iter(of_one).buffer_unordered(DATABASES);
        while let Some(answers) = done.next().await {
            for (i, a) in answers {
                out[i] = a;
            }
        }
        drop(done);
        Ok(tenants.into_iter().zip(out).collect())
    }
}

/// The answers of one database's tenants, until it counts as down.
async fn in_turn<T, F>(
    of: Vec<(usize, uuid::Uuid)>,
    read: &impl Fn(TenantId) -> F,
) -> Vec<(usize, Result<T, KernelError>)>
where
    F: Future<Output = Result<T, KernelError>>,
{
    let (mut out, mut silent) = (vec![], 0);
    for (i, id) in of {
        if silent == DOWN_AFTER {
            break;
        }
        match tokio::time::timeout(WAIT, read(TenantId(id))).await {
            Err(_) => {
                silent += 1;
                out.push((i, Err(KernelError::Db("no answer in time".into()))));
            }
            Ok(r) => {
                silent = 0;
                out.push((i, r));
            }
        }
    }
    out
}
