//! Subscription metrics computed from MRR movements: the MRR series with its
//! monthly breakdown, churn and retention over a window, and cohorts. Pure
//! functions, so they are tested without a database.

use std::collections::{BTreeMap, HashMap};

use serde::Serialize;
use texink_db::finance::Movement;
use time::{Date, Month, OffsetDateTime, Time};
use utoipa::ToSchema;

/// One month of the MRR chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
pub struct MrrMonth {
    /// `YYYY-MM`.
    pub month: String,
    /// MRR at the end of the month (now, for the current one).
    pub mrr: i64,
    /// Paying customers at the end of the month.
    pub customers: i64,
    pub new: i64,
    pub expansion: i64,
    /// Negative.
    pub contraction: i64,
    /// Negative.
    pub churn: i64,
    pub reactivation: i64,
}

/// Churn and retention over a window, for customers paying at its start.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
pub struct Retention {
    pub days: i64,
    pub customers_start: i64,
    pub mrr_start: i64,
    /// Customers paying at the start and not at the end.
    pub churned_customers: i64,
    /// Share of customers lost (0 to 1).
    pub logo_churn: Option<f64>,
    /// Share of starting MRR lost to churn and downgrades (0 to 1).
    pub revenue_churn: Option<f64>,
    /// MRR of the starting customers at the end over their MRR at the start.
    pub net_retention: Option<f64>,
    /// As above, without upgrades (at most 1).
    pub gross_retention: Option<f64>,
    /// Sums of movements in the window, by kind.
    pub new: i64,
    pub expansion: i64,
    pub contraction: i64,
    pub churn: i64,
    pub reactivation: i64,
}

/// Customers who started paying in one month and how many still pay
/// 0, 1, 2… months later.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
pub struct Cohort {
    /// `YYYY-MM`.
    pub month: String,
    pub customers: i64,
    /// Paying customers at the end of each following month, starting with
    /// the cohort's own month.
    pub retained: Vec<i64>,
}

/// MRR per customer at instant `t` (movements before `t`).
pub fn state_at(movements: &[Movement], t: OffsetDateTime) -> HashMap<&str, i64> {
    let mut state: HashMap<&str, i64> = HashMap::new();
    for m in movements.iter().take_while(|m| m.at < t) {
        *state.entry(m.customer_id.as_str()).or_default() += m.delta;
    }
    state
}

fn paying(state: &HashMap<&str, i64>) -> (i64, i64) {
    let mrr = state.values().filter(|v| **v > 0).sum();
    let customers = state.values().filter(|v| **v > 0).count() as i64;
    (mrr, customers)
}

/// The first instant of the month `t` falls in (UTC).
pub fn month_of(t: OffsetDateTime) -> OffsetDateTime {
    let d = t.date();
    Date::from_calendar_date(d.year(), d.month(), 1)
        .unwrap_or(d)
        .with_time(Time::MIDNIGHT)
        .assume_utc()
}

/// The month start `n` months after `m` (a month start).
pub fn add_months(m: OffsetDateTime, n: i32) -> OffsetDateTime {
    let d = m.date();
    let index = d.year() * 12 + i32::from(u8::from(d.month())) - 1 + n;
    let (year, month) = (index.div_euclid(12), index.rem_euclid(12) + 1);
    let month = Month::try_from(u8::try_from(month).unwrap_or(1)).unwrap_or(Month::January);
    Date::from_calendar_date(year, month, 1)
        .unwrap_or(d)
        .with_time(Time::MIDNIGHT)
        .assume_utc()
}

pub fn month_key(m: OffsetDateTime) -> String {
    format!("{:04}-{:02}", m.year(), u8::from(m.month()))
}

/// The last `months` months up to `now`, oldest first. `movements` must be
/// sorted by time.
pub fn mrr_series(movements: &[Movement], months: i32, now: OffsetDateTime) -> Vec<MrrMonth> {
    let current = month_of(now);
    (0..months.max(1))
        .rev()
        .map(|back| {
            let start = add_months(current, -back);
            let end = add_months(start, 1).min(now);
            let (mrr, customers) = paying(&state_at(movements, end));
            let mut row = MrrMonth {
                month: month_key(start),
                mrr,
                customers,
                ..MrrMonth::default()
            };
            for m in movements.iter().filter(|m| m.at >= start && m.at < end) {
                match m.kind.as_str() {
                    "new" => row.new += m.delta,
                    "expansion" => row.expansion += m.delta,
                    "contraction" => row.contraction += m.delta,
                    "churn" => row.churn += m.delta,
                    _ => row.reactivation += m.delta,
                }
            }
            row
        })
        .collect()
}

fn ratio(n: i64, d: i64) -> Option<f64> {
    (d > 0).then(|| n as f64 / d as f64)
}

/// Churn and retention between `now - days` and `now`.
pub fn retention(movements: &[Movement], days: i64, now: OffsetDateTime) -> Retention {
    let start = now - time::Duration::days(days);
    let before = state_at(movements, start);
    let after = state_at(movements, now);
    let starting: Vec<(&str, i64)> = before
        .iter()
        .filter(|(_, v)| **v > 0)
        .map(|(k, v)| (*k, *v))
        .collect();
    let mrr_start: i64 = starting.iter().map(|(_, v)| v).sum();
    let customers_start = starting.len() as i64;
    let mut kept = 0;
    let mut kept_capped = 0;
    let mut churned = 0;
    for (customer, was) in &starting {
        let now_mrr = after.get(customer).copied().unwrap_or(0).max(0);
        if now_mrr == 0 {
            churned += 1;
        }
        kept += now_mrr;
        kept_capped += now_mrr.min(*was);
    }
    let mut r = Retention {
        days,
        customers_start,
        mrr_start,
        churned_customers: churned,
        logo_churn: ratio(churned, customers_start),
        revenue_churn: ratio(mrr_start - kept_capped, mrr_start),
        net_retention: ratio(kept, mrr_start),
        gross_retention: ratio(kept_capped, mrr_start),
        ..Retention::default()
    };
    for m in movements.iter().filter(|m| m.at >= start && m.at < now) {
        match m.kind.as_str() {
            "new" => r.new += m.delta,
            "expansion" => r.expansion += m.delta,
            "contraction" => r.contraction += m.delta,
            "churn" => r.churn += m.delta,
            _ => r.reactivation += m.delta,
        }
    }
    r
}

/// Cohorts by the month each customer first paid, for the last `months`.
pub fn cohorts(movements: &[Movement], months: i32, now: OffsetDateTime) -> Vec<Cohort> {
    let current = month_of(now);
    let first_month = add_months(current, -(months.max(1) - 1));
    let mut first: BTreeMap<&str, OffsetDateTime> = BTreeMap::new();
    for m in movements.iter().filter(|m| m.delta > 0) {
        first
            .entry(m.customer_id.as_str())
            .or_insert(month_of(m.at));
    }
    // Paying customers at the end of each month.
    let mut ends: Vec<(OffsetDateTime, HashMap<&str, i64>)> = Vec::new();
    let mut m = first_month;
    while m <= current {
        ends.push((m, state_at(movements, add_months(m, 1).min(now))));
        m = add_months(m, 1);
    }
    ends.iter()
        .map(|(month, _)| {
            let members: Vec<&str> = first
                .iter()
                .filter(|(_, f)| *f == month)
                .map(|(c, _)| *c)
                .collect();
            let retained = ends
                .iter()
                .filter(|(m, _)| m >= month)
                .map(|(_, state)| {
                    members
                        .iter()
                        .filter(|c| state.get(*c).copied().unwrap_or(0) > 0)
                        .count() as i64
                })
                .collect();
            Cohort {
                month: month_key(*month),
                customers: members.len() as i64,
                retained,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    fn mv(customer: &str, at: OffsetDateTime, kind: &str, delta: i64) -> Movement {
        Movement {
            subscription_id: format!("sub_{customer}"),
            customer_id: customer.into(),
            at,
            kind: kind.into(),
            delta,
            currency: "usd".into(),
            plan: None,
        }
    }

    fn sample() -> Vec<Movement> {
        vec![
            mv("a", datetime!(2026-09-05 0:00 UTC), "new", 1000),
            mv("b", datetime!(2026-10-10 0:00 UTC), "new", 2000),
            mv("a", datetime!(2026-11-02 0:00 UTC), "expansion", 500),
            mv("b", datetime!(2026-11-20 0:00 UTC), "churn", -2000),
            mv("c", datetime!(2026-12-01 0:00 UTC), "new", 900),
        ]
    }

    #[test]
    fn months_roll() {
        let m = datetime!(2026-12-01 0:00 UTC);
        assert_eq!(month_key(add_months(m, 1)), "2027-01");
        assert_eq!(month_key(add_months(m, -12)), "2025-12");
        assert_eq!(month_of(datetime!(2026-12-17 15:00 UTC)), m);
    }

    #[test]
    fn series_sums_movements() {
        let now = datetime!(2026-12-17 12:00 UTC);
        let s = mrr_series(&sample(), 4, now);
        assert_eq!(s.len(), 4);
        assert_eq!(s[0].month, "2026-09");
        assert_eq!((s[0].mrr, s[0].customers, s[0].new), (1000, 1, 1000));
        assert_eq!((s[1].mrr, s[1].customers), (3000, 2));
        assert_eq!((s[2].mrr, s[2].expansion, s[2].churn), (1500, 500, -2000));
        assert_eq!((s[3].mrr, s[3].customers, s[3].new), (2400, 2, 900));
    }

    #[test]
    fn retention_over_window() {
        let now = datetime!(2026-12-17 12:00 UTC);
        // Window from 2026-10-18: a (1000) and b (2000) pay at the start.
        let r = retention(&sample(), 60, now);
        assert_eq!(
            (r.customers_start, r.mrr_start, r.churned_customers),
            (2, 3000, 1)
        );
        assert_eq!(r.logo_churn, Some(0.5));
        assert_eq!(r.net_retention, Some(1500.0 / 3000.0));
        assert_eq!(r.gross_retention, Some(1000.0 / 3000.0));
        assert_eq!(r.new, 900);
    }

    #[test]
    fn cohorts_follow_customers() {
        let now = datetime!(2026-12-17 12:00 UTC);
        let c = cohorts(&sample(), 4, now);
        assert_eq!(c[0].month, "2026-09");
        assert_eq!(c[0].retained, vec![1, 1, 1, 1]);
        assert_eq!(c[1].month, "2026-10");
        assert_eq!(c[1].retained, vec![1, 0, 0]);
        assert_eq!(c[3].retained, vec![1]);
    }
}
