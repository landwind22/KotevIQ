//! The clock alert N-19: a PC compares the times other PCs write with its own clock.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::{Team, open_tender};
use kotev_domain::event::{CriticalFlagSet, EventBody};
use kotev_testkit::fixtures::ts;

const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A day after the team last wrote, the Authority's PC, the sequencer, writes with its clock a
/// month behind. Every other PC holds that event a month after it says it was written, and
/// raises N-19. The write itself goes through: the alert never blocks one.
#[test]
fn n_19_a_sequencer_clock_a_month_behind_raises_the_clock_alert_on_the_other_pcs() {
    let team = Team::enrolled();
    let workpack_id = open_tender(&team);
    for pc in team.pcs() {
        let report = pc.app().sync().unwrap();
        assert!(!report.raises_n_19(), "{:?}: honest clocks raise nothing: {report:?}", pc.role);
    }

    team.set_clocks("2027-02-02T12:00:00Z");
    team.authority.app().sync().unwrap();
    team.authority.set_clock(ts("2027-01-02T12:00:00Z"));
    let flag = EventBody::CriticalFlagSet(CriticalFlagSet { critical: true });
    team.authority.app().execute(workpack_id, flag).unwrap();
    team.authority.app().sync().unwrap();
    for pc in [&team.bid_manager, &team.hse_lead, &team.finance_lead] {
        let report = pc.app().sync().unwrap();
        assert!(report.raises_n_19(), "{:?}: {report:?}", pc.role);
        assert!(report.clock_offset_ms.is_some_and(|offset| offset < -30 * DAY_MS), "{report:?}");
        assert!(!report.raises_n_17(), "the event itself is not refused");
    }
}
