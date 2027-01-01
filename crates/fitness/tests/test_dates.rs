//! Lesson tdate-1: a lease and a next try are compared with the database's clock, which no test sets. A test that means
//! "not over yet" and writes a near date is green until that day and stops every branch after it.
//!
//! What it sees: `lease_until = '<date>'` and `next_at = '<date>'` in any Rust file under `crates/`, from 2027 to 2099.
//! What it does not: a date bound as a value, and a date the test compares with a clock it sets itself.
use fitness::*;

const FIELDS: [&str; 2] = ["lease_until", "next_at"];

/// The dates of `src` that will be over one day: line and text.
fn over_one_day(src: &str) -> Vec<(usize, String)> {
    let mut out = vec![];
    for (n, line) in src.lines().enumerate() {
        for field in FIELDS {
            for (i, _) in line.match_indices(field) {
                let Some(date) = line[i + field.len()..].trim_start().strip_prefix('=') else {
                    continue;
                };
                let Some(date) = date.trim_start().strip_prefix('\'') else {
                    continue;
                };
                let year = date.get(..4).and_then(|y| y.parse::<u32>().ok());
                if year.is_some_and(|y| (2027..2100).contains(&y)) {
                    out.push((n + 1, line.trim().to_string()));
                }
            }
        }
    }
    out
}

#[test]
fn a_lease_in_a_test_never_ends_by_itself() {
    let mut found = vec![];
    for f in files(&root().join("crates"), &["rs"]) {
        for (line, text) in over_one_day(&read(&f)) {
            found.push(format!("{}:{line}: {text}", rel(&f)));
        }
    }
    assert!(
        found.is_empty(),
        "A DATE THAT WILL BE OVER ONE DAY (write 2100-01-01, or now() + interval):\n{}",
        found.join("\n")
    );
}

/// The scan can fail: the line that stopped every branch on 1 January 2027, and those it leaves alone.
#[test]
fn the_scan_finds_a_date_that_will_be_over() {
    let set = |field: &str, date: &str| over_one_day(&format!("{field} = {date}")).len();
    assert_eq!(set("lease_until", "'2027-01-01'"), 1);
    assert_eq!(set("next_at", "'2099-12-31T00:00:00Z'"), 1);
    assert_eq!(set("next_at", "'2100-01-01'"), 0, "far enough");
    assert_eq!(set("next_at", "'2026-12-01'"), 0, "over already");
    assert_eq!(set("lease_until", "now() + interval '1 hour'"), 0);
}
