//! FR-23: what follows the close of a tender. Each PC warns before the retention period ends
//! (N-18), and then the Authority's PC asks for the deletion by itself (ADR-0066).

use kotev_app::AppError;
use kotev_app::ports::{LocalPolicy as _, WorkPackStore as _};
use kotev_crypto::directory::DeviceStatus;
use kotev_domain::ids::WorkpackId;
use kotev_domain::org::Role;
use kotev_domain::state::TenderState;
use kotev_domain::tender::TenderStatus;
use kotev_domain::time::UtcMillis;
use kotev_store::InAppAlert;
use serde::Serialize;

use crate::app::App;

/// How long the warning stands on the Authority's PC before that PC asks for the deletion.
const WARNING_DAYS: u32 = 7;
const WARNING: &str = "N-18";

/// What happens to a tender after its close, as the outcomes panel says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct RetentionView {
    /// The days from the close to the end of the retention period.
    pub days: u32,
    /// None while the tender is open.
    pub ends_at: Option<UtcMillis>,
    /// False when only two shares of the recovery kit can delete the tender (ADR-0044).
    pub by_itself: bool,
}

impl App {
    pub(crate) fn retention_view(
        &self,
        workpack_id: WorkpackId,
        state: &TenderState,
    ) -> Result<RetentionView, AppError> {
        Ok(RetentionView {
            days: self.store.org_policy()?.retention_days_after_close,
            ends_at: state.tender.as_ref().and_then(|tender| tender.retention_until),
            by_itself: self.is_deleted_by_itself(workpack_id)?,
        })
    }

    /// Whether the PC that must confirm the deletion can: it never held the sequencer role, and
    /// it still belongs to the organisation.
    fn is_deleted_by_itself(&self, workpack_id: WorkpackId) -> Result<bool, AppError> {
        let Some(confirming) = self.service.retention_confirming_device(workpack_id)? else { return Ok(false) };
        let directory = self.org.current()?;
        Ok(directory
            .entries()
            .iter()
            .any(|entry| entry.device.device_id == confirming && entry.status == DeviceStatus::Active))
    }

    /// The N-18 alert of a tender whose retention period ends within the warning time or has
    /// ended. The store keeps the first one, so its time is when this PC began to warn.
    pub(crate) fn retention_alert(
        &self,
        workpack_id: WorkpackId,
        state: &TenderState,
        now: UtcMillis,
    ) -> Result<Option<InAppAlert>, AppError> {
        let Some(tender) = state.tender.as_ref() else { return Ok(None) };
        let Some(until) = tender.retention_until.filter(|until| now.plus_days(WARNING_DAYS) >= *until) else {
            return Ok(None);
        };
        let day = until.date_in(&self.time_zone);
        let next = if self.is_deleted_by_itself(workpack_id)? {
            "KotevIQ then deletes it on every PC. Save what you need before that day."
        } else {
            "KotevIQ cannot delete it by itself. The Authority deletes it with two recovery shares."
        };
        Ok(Some(InAppAlert {
            alert_id: self.ids.next(),
            tender_id: Some(workpack_id),
            code: WARNING.to_owned(),
            recipient_key: None,
            summary: format!("The retention period of {} ends on {day}. {next}", tender.title),
            created_at: now,
            acknowledged_at: None,
            dedupe_key: format!("{WARNING}/{workpack_id}/{}", until.get()),
        }))
    }

    /// Asks for the deletion of each closed tender whose retention period has ended, once this PC
    /// has warned about it for [`WARNING_DAYS`]. A tender that no PC could confirm is left alone.
    /// Safe on every pass: a request that is already there is not written again.
    pub(crate) fn request_due_shreds(&self, now: UtcMillis) -> Result<(), AppError> {
        let actor = self.actor()?;
        if actor.role != Role::Authority {
            return Ok(());
        }
        for workpack_id in self.workpacks()? {
            if self.store.shredded(workpack_id)?.is_some() {
                continue;
            }
            let fold = self.service.view(workpack_id)?;
            let ended = fold.state.tender.as_ref().is_some_and(|tender| {
                tender.status == TenderStatus::Closed && tender.retention_until.is_some_and(|until| now >= until)
            });
            if !ended
                || self.applied_shred_request(workpack_id, &fold)?.is_some()
                || !self.warned_long_enough(workpack_id, now)?
                || !self.is_deleted_by_itself(workpack_id)?
            {
                continue;
            }
            match self.request_retention_shred(workpack_id) {
                // This PC is not the tender's sequencer: the one that is asks.
                Ok(()) | Err(AppError::Domain(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn warned_long_enough(&self, workpack_id: WorkpackId, now: UtcMillis) -> Result<bool, AppError> {
        Ok(self.store.in_app_alerts(Some(workpack_id))?.iter().any(|alert| {
            alert.code == WARNING
                && alert.tender_id == Some(workpack_id)
                && now >= alert.created_at.plus_days(WARNING_DAYS)
        }))
    }
}
