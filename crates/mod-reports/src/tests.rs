//! Unit tests of the module's wiring to the pack (database behaviour is in `crates/server/tests/reports.rs`).
use super::*;

#[test]
fn tables_and_states_come_from_the_pack() {
    let m = manifest::tutoring();
    let t = Tables::of(m).unwrap();
    // Found through the `ref` of the section's and score row's fields, not named in code.
    assert_eq!(t.reports, m.blueprint_for_table(&t.reports).unwrap().table);
    assert_eq!(
        t.report_initial,
        m.blueprint_for_table(&t.reports)
            .unwrap()
            .lifecycle
            .as_ref()
            .unwrap()
            .initial
    );
    let s = digest::States::of(m).unwrap();
    let bp = m.blueprint_for_table(&t.sections).unwrap();
    assert_ne!(t.sections, t.scores);
    let lc = bp.lifecycle.as_ref().unwrap();
    assert_eq!(s.draft, lc.initial);
    for st in [&s.handed_in, &s.validated] {
        assert!(lc.has_state(st), "{st}");
    }
    assert_ne!(s.handed_in, s.validated);
    let mut frozen = s.frozen.clone();
    frozen.sort();
    assert_eq!(
        frozen,
        ["archived", "cancelled"],
        "WHERE A REPORT IS FROZEN"
    );
}
