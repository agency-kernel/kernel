//! Nested rows (planning step 8): a list of occurrences with each joint session's children under it. Pure: it
//! only arranges what the caller's list returned (the kernel filtered it by the caller's view), so a child is
//! nested only under a parent the caller sees and never brings a sibling the caller may not see. A child whose
//! parent is not in the list (hidden, or on another page) stays a row of its own.
use crate::Occurrence;

/// One row of a nested list: an occurrence and its children found in the same list, in list order.
#[derive(Debug, Clone, PartialEq)]
pub struct Nested {
    pub row: Occurrence,
    pub children: Vec<Occurrence>,
}

pub fn nest(rows: Vec<Occurrence>) -> Vec<Nested> {
    let ids: std::collections::BTreeSet<_> = rows.iter().map(|o| o.id.0).collect();
    let (kids, top): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .partition(|o| o.parent_id.is_some_and(|p| ids.contains(&p)));
    top.into_iter()
        .map(|row| Nested {
            children: kids
                .iter()
                .filter(|k| k.parent_id == Some(row.id.0))
                .cloned()
                .collect(),
            row,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use kernel_api::{RecordId, Utc, Uuid};

    fn occ(id: Uuid, parent: Option<Uuid>) -> Occurrence {
        Occurrence {
            id: RecordId(id),
            site_id: Uuid::nil(),
            provider_id: Uuid::nil(),
            beneficiary_id: Uuid::nil(),
            substitute_id: None,
            status: "planned".into(),
            title: "t".into(),
            starts_at: Utc::now(),
            ends_at: Utc::now(),
            video_join_url: None,
            series_id: None,
            original_start: None,
            time_zone: None,
            overridden: false,
            closed_day_allowed: false,
            kind: Some("tutorial".into()),
            parent_id: parent,
            classroom_id: None,
            version: 1,
        }
    }

    #[test]
    fn children_nest_under_a_listed_parent_only() {
        let (p, a, b, orphan, hidden) = (
            Uuid::now_v7(),
            Uuid::now_v7(),
            Uuid::now_v7(),
            Uuid::now_v7(),
            Uuid::now_v7(),
        );
        let out = nest(vec![
            occ(a, Some(p)),
            occ(p, None),
            occ(orphan, Some(hidden)),
            occ(b, Some(p)),
        ]);
        let shape: Vec<(Uuid, Vec<Uuid>)> = out
            .iter()
            .map(|n| (n.row.id.0, n.children.iter().map(|c| c.id.0).collect()))
            .collect();
        assert_eq!(shape, vec![(p, vec![a, b]), (orphan, vec![])]);
    }
}
