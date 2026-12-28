//! How much memory a report would need, estimated from its counts before it is generated (Sprint
//! 8a, D-034). Every crop and photo is held until the PDF is written, so the peak grows in a straight
//! line with the project, and a phone may run out. The app warns past [`LIMIT_MB`]; it never blocks.
//!
//! The figures are fitted to the P30 runs of D-033 (app + WebView renderer, D-029's rule), with
//! 640 px photos, 800 px open crops and 600 px closed ones: fit them again when any of those change.
//! Measured: the base, and the cost of a closed entry. Inferred: how an open entry's cost splits
//! between the entry and its photos, and the cost of a further plan (its overview, 1024 px RGB).
use checkflat_core::models::Observation;
use checkflat_core::repo::{observations, photos};
use checkflat_core::rusqlite::Connection;
use serde::Serialize;

use crate::data::{in_selection, resolve_selection};
use crate::Result;

/// The report-generation limit on a phone (D-026).
pub const LIMIT_MB: f64 = 650.0;

const BASE_MB: f64 = 317.0;
const OPEN_MB: f64 = 1.1;
const PHOTO_MB: f64 = 0.9;
const CLOSED_MB: f64 = 1.37;
const EXTRA_PLAN_MB: f64 = 2.2;

/// What the report of a selection holds.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    pub open: usize,
    /// Photos of the open observations (closed ones print none).
    pub photos: usize,
    pub closed: usize,
    /// Plans with an open observation: each prints its overview once.
    pub plans: usize,
}

impl Counts {
    /// The estimated peak, in MB.
    pub fn mb(&self) -> f64 {
        BASE_MB
            + OPEN_MB * self.open as f64
            + PHOTO_MB * self.photos as f64
            + CLOSED_MB * self.closed as f64
            + EXTRA_PLAN_MB * self.plans.saturating_sub(1) as f64
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Estimate {
    pub open: usize,
    pub photos: usize,
    pub closed: usize,
    pub mb: f64,
    /// The estimate is past [`LIMIT_MB`].
    pub over: bool,
}

impl From<Counts> for Estimate {
    fn from(c: Counts) -> Estimate {
        let mb = c.mb();
        Estimate { open: c.open, photos: c.photos, closed: c.closed, mb, over: mb > LIMIT_MB }
    }
}

/// The estimate for the report `collect` would make of this selection (`None` = all fractions).
/// Reads only: unlike `collect` it freezes no number.
pub fn estimate(conn: &Connection, project_id: &str, selection: Option<&[String]>) -> Result<Estimate> {
    let selection = selection.map(|codes| resolve_selection(conn, project_id, codes)).transpose()?;
    let included = |o: &Observation| in_selection(selection.as_deref(), o);
    let open: Vec<Observation> = observations::list_open_for_project(conn, project_id)?.into_iter().filter(included).collect();
    let mut plans: Vec<&str> = open.iter().map(|o| o.plan_id.as_str()).collect();
    plans.sort_unstable();
    plans.dedup();
    let counts = Counts {
        photos: open.iter().map(|o| Ok(photos::list_for_observation(conn, &o.id)?.len())).sum::<Result<usize>>()?,
        plans: plans.len(),
        closed: observations::list_closed_for_project(conn, project_id)?.into_iter().filter(included).count(),
        open: open.len(),
    };
    Ok(counts.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(open: usize, photos: usize, closed: usize) -> Counts {
        Counts { open, photos, closed, plans: usize::from(open > 0) }
    }

    /// D-033's second re-measure (closed crops at 600 px), peak total by D-029's rule.
    #[test]
    fn the_estimate_is_within_one_per_cent_of_the_p30_runs() {
        for (c, measured) in [(counts(56, 168, 0), 528.0), (counts(56, 168, 40), 582.5), (counts(0, 0, 40), 371.3)] {
            let off = (c.mb() - measured).abs() / measured;
            assert!(off < 0.01, "{c:?}: {:.1} MB against {measured} measured", c.mb());
        }
    }

    #[test]
    fn it_warns_from_the_88th_closed_entry_beside_56_open_ones() {
        assert!(!Estimate::from(counts(56, 168, 87)).over);
        assert!(Estimate::from(counts(56, 168, 88)).over);
    }

    #[test]
    fn a_further_plan_costs_its_overview_and_an_empty_report_nothing() {
        let one = counts(10, 30, 0);
        assert!((Counts { plans: 3, ..one }.mb() - one.mb() - 4.4).abs() < 1e-9);
        assert_eq!(Counts::default().mb(), BASE_MB);
    }
}
