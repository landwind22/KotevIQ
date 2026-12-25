//! Local alert addresses stay on this PC and round-trip through the store.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use common::Team;
use kotev_desktop::ErrorCode;

#[test]
fn n_01_notification_settings_round_trip_without_leaving_this_pc() {
    let team = Team::enrolled();
    let saved = team
        .authority
        .app()
        .save_notification_settings_view(
            Some("authority@example.test"),
            Some("kotev-authority"),
            Some("+2348005550101"),
            "Africa/Lagos",
            false,
        )
        .unwrap();
    assert_eq!(saved.email.as_deref(), Some("authority@example.test"));
    assert_eq!(saved.time_zone, "Africa/Lagos");
    let loaded = team.authority.app().notification_settings_view().unwrap();
    assert_eq!(loaded, saved);
}

#[test]
fn n_01_notification_settings_refuse_an_email_without_an_at_sign() {
    let team = Team::enrolled();
    let error = team
        .authority
        .app()
        .save_notification_settings_view(Some("not-an-email"), None, None, "Africa/Lagos", false)
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Invalid);
}
