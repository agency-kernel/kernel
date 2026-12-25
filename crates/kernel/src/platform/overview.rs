//! The console's home page (ADR 029): how many tenants, support grants and operator requests stand where. Counts only:
//! no tenant and no person is named; the lists behind each number have their own routes, and
//! stop at the list limit, which the counts do not.
use kernel_api::PortResult;

use super::{Operator, access};
use crate::Kernel;

/// What stands where on the platform now.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overview {
    pub tenants_active: i64,
    pub tenants_suspended: i64,
    /// Support grants an operator can read under now.
    pub support_live: i64,
    /// Support requests that wait for a second operator.
    pub support_waiting: i64,
    /// Requests to add or remove an operator that wait for a second admin.
    pub operator_requests_waiting: i64,
    /// Tenants whose database did not answer: their support grants are not in the numbers.
    pub unreachable: i64,
}

impl Kernel {
    /// The numbers of the console's home page. Each needs the right to view the list it counts.
    pub async fn platform_overview(&self, by: &Operator) -> PortResult<Overview> {
        for area in [access::TENANTS, access::GRANTS, access::OPERATORS] {
            by.require(access::VIEW, area)?;
        }
        let mut o = Overview {
            operator_requests_waiting: self.operator_requests_waiting().await?,
            ..Overview::default()
        };
        for (t, grants) in self.across_tenants(|t| self.support_counts(t)).await? {
            match t.suspended_at {
                None => o.tenants_active += 1,
                Some(_) => o.tenants_suspended += 1,
            }
            match grants {
                Ok((live, waiting)) => {
                    o.support_live += live;
                    o.support_waiting += waiting;
                }
                Err(_) => o.unreachable += 1,
            }
        }
        Ok(o)
    }
}
