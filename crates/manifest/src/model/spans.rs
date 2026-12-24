//! Yearly spans (type `span_set`): the named parts of a year an agency sets once (its school terms), and the dates they
//! take in one given year.
use super::*;
use chrono::{Datelike, NaiveDate};

/// The spans of a relative filter that an agency's own calendar gives.
pub const CALENDAR_SPANS: [&str; 2] = ["this_term", "this_school_year"];

/// `calendar:` of the one blueprint whose records are the agency's calendar (its school years and terms). Each span
/// is the record that holds today among those matching its conditions: a relative filter covers that record's days.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CalendarDecl {
    /// Date fields: the first and the last day of a record.
    pub from: String,
    pub to: String,
    /// The org unit a record is for: the one highest in the tree speaks for the agency.
    pub unit: String,
    /// Span ([`CALENDAR_SPANS`]) to the text fields and values its records have.
    pub spans: BTreeMap<String, BTreeMap<String, String>>,
}

impl CalendarDecl {
    pub fn check(&self, b: &Blueprint) -> Result<(), String> {
        let is = |f: &str, ty| b.field(f).is_some_and(|f| f.ty == ty);
        let text = |f: &String| is(f, FieldType::Text);
        let ok = is(&self.from, FieldType::Date)
            && is(&self.to, FieldType::Date)
            && is(&self.unit, FieldType::Uuid)
            && self
                .spans
                .iter()
                .all(|(s, w)| CALENDAR_SPANS.contains(&s.as_str()) && w.keys().all(text));
        ok.then_some(())
            .ok_or_else(|| "calendar: a span or a field does not fit".to_string())
    }
}

/// One part of the year, from the month and day `starts` to `ends` (both included, `MM-DD`), possibly over new year.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct YearSpan {
    pub name: String,
    pub starts: String,
    pub ends: String,
}

/// `MM-DD` in `year`. 29 February is refused (it does not come every year): a common year reads it as no date.
fn day(year: i32, md: &str) -> Option<NaiveDate> {
    (md.len() == 5)
        .then(|| format!("{year:04}-{md}").parse().ok())
        .flatten()
}

impl YearSpan {
    /// The spans of a `span_set` value, or nothing when it is not one: names, days that come every year, in order
    /// over one year and never overlapping. How long a name may be is the kernel's check.
    pub fn set_of(v: &Json) -> Option<Vec<YearSpan>> {
        const COMMON: i32 = 2001;
        let set: Vec<YearSpan> = Vec::deserialize(v).ok()?;
        let mut last: Option<i64> = None;
        let mut first = None;
        for s in &set {
            if s.name.trim().is_empty() {
                return None;
            }
            let (a, z) = (day(COMMON, &s.starts)?, day(COMMON, &s.ends)?);
            let first = *first.get_or_insert(a);
            // Days since the first span's start, over one year.
            let at = |d: NaiveDate| (d - first).num_days().rem_euclid(365);
            if last.is_some_and(|l| at(a) <= l) || at(z) < at(a) {
                return None;
            }
            last = Some(at(z));
        }
        Some(set)
    }

    /// Its days in the year from `from` to `to`, cut to them: `None` when it has none there. A year that starts a few
    /// days before its first span meets the end of its last one twice: the longest stretch is the span's.
    pub fn within(&self, from: NaiveDate, to: NaiveDate) -> Option<(NaiveDate, NaiveDate)> {
        (from.year() - 1..=to.year())
            .filter_map(|y| {
                let a = day(y, &self.starts)?;
                let z = day(y, &self.ends)?;
                let z = if z < a { day(y + 1, &self.ends)? } else { z };
                let (a, z) = (a.max(from), z.min(to));
                (a <= z).then_some((a, z))
            })
            .max_by_key(|(a, z)| *z - *a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(v: &[(&str, &str)]) -> Option<Vec<YearSpan>> {
        let j: Vec<Json> = v
            .iter()
            .map(|(a, z)| serde_json::json!({ "name": "T", "starts": a, "ends": z }))
            .collect();
        YearSpan::set_of(&Json::from(j))
    }

    #[test]
    fn spans_come_every_year_in_order_without_overlap() {
        assert!(set(&[]).is_some());
        assert!(set(&[("09-01", "12-31"), ("01-01", "03-31"), ("04-01", "08-31")]).is_some());
        assert!(set(&[("11-15", "02-10"), ("02-11", "06-30")]).is_some());
        for bad in [
            &[("09-01", "12-31"), ("12-31", "03-31")][..],
            &[("09-01", "12-31"), ("04-01", "07-05"), ("01-01", "03-31")],
            &[("09-01", "12-31"), ("01-01", "09-01")],
            &[("02-29", "03-31")],
            &[("9-1", "12-31")],
            &[("13-01", "12-31")],
        ] {
            assert!(set(bad).is_none(), "{bad:?} is accepted");
        }
    }

    #[test]
    fn a_span_is_cut_to_the_year_it_falls_in() {
        let d = |s: &str| s.parse::<NaiveDate>().unwrap();
        let s = set(&[("09-01", "12-31"), ("01-01", "03-31"), ("04-01", "07-31")]).unwrap();
        let year = (d("2026-09-03"), d("2027-07-05"));
        let got: Vec<_> = s.iter().map(|s| s.within(year.0, year.1)).collect();
        assert_eq!(
            got,
            [
                Some((d("2026-09-03"), d("2026-12-31"))),
                Some((d("2027-01-01"), d("2027-03-31"))),
                Some((d("2027-04-01"), d("2027-07-05"))),
            ]
        );
        assert_eq!(s[2].within(d("2026-09-01"), d("2027-02-28")), None);
        // the pack's terms leave no day out: a year from late August meets the third one at both ends
        let s = set(&[("09-01", "12-31"), ("01-01", "03-31"), ("04-01", "08-31")]).unwrap();
        for from in [d("2026-08-24"), d("2026-08-31")] {
            assert_eq!(
                s[2].within(from, d("2027-07-05")),
                Some((d("2027-04-01"), d("2027-07-05"))),
                "a year from {from} loses its last term"
            );
        }
        let over = &set(&[("11-15", "02-10")]).unwrap()[0];
        assert_eq!(
            over.within(d("2027-01-04"), d("2027-12-18")),
            Some((d("2027-01-04"), d("2027-02-10")))
        );
    }
}
