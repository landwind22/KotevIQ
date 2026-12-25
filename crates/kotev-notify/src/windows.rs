//! Windows scheduled toasts and the per-user Task Scheduler entry.
//!
//! Layer 2 places a `ScheduledToastNotification` whose tag is a short hash of the row's
//! `dedupe_key`, because Windows caps a toast tag at 64 characters. Layer 3 writes one
//! per-user task that runs this executable with `--deliver-due` at the next due time.
//! Both copies can be withdrawn by that tag or task name when the deadline moves.

use std::fs;
use std::path::Path;
use std::process::Command;

use kotev_app::ports::{PortError, PortErrorKind, PortResult};
use kotev_domain::time::UtcMillis;
use windows::Data::Xml::Dom::XmlDocument;
use windows::Foundation::DateTime;
use windows::UI::Notifications::{ScheduledToastNotification, ToastNotificationManager};
use windows::core::HSTRING;
use windows_collections::IVectorView;

/// The `AppUserModelID` the installer registers. It must stay under 129 characters.
pub const AUMID: &str = "com.kotev.desktop";

/// The one per-user task that starts the headless run.
pub const TASK_NAME: &str = "KotevIQ-deliver-due";

/// Unix epoch to the Windows `DateTime` epoch, in milliseconds.
const UNIX_TO_WINDOWS_MS: i64 = 11_644_473_600_000;

/// Schedules a toast for `deliver_at`. Scheduling the same tag again replaces the earlier toast.
pub fn stage_toast(tag: &str, body: &str, deliver_at: UtcMillis) -> PortResult<()> {
    let xml = XmlDocument::new().map_err(|_| unavailable("toast xml"))?;
    xml.LoadXml(&HSTRING::from(toast_xml(body))).map_err(|_| unavailable("toast xml"))?;
    let toast = ScheduledToastNotification::CreateScheduledToastNotification(&xml, windows_time(deliver_at))
        .map_err(|_| unavailable("scheduled toast"))?;
    toast.SetTag(&HSTRING::from(tag)).map_err(|_| unavailable("toast tag"))?;
    notifier()?.AddToSchedule(&toast).map_err(|_| unavailable("schedule toast"))
}

/// Removes the scheduled toast with this tag. A tag Windows no longer holds succeeds.
pub fn withdraw_toast(tag: &str) -> PortResult<()> {
    let notifier = notifier()?;
    let scheduled = notifier.GetScheduledToastNotifications().map_err(|_| unavailable("list scheduled toasts"))?;
    for toast in scheduled_toasts(&scheduled)? {
        if toast.Tag().is_ok_and(|value| value == tag) {
            notifier.RemoveFromSchedule(&toast).map_err(|_| unavailable("withdraw toast"))?;
        }
    }
    Ok(())
}

/// Creates or replaces the per-user task that runs `exe --deliver-due` at `deliver_at`.
pub fn stage_task(exe: &Path, deliver_at: UtcMillis) -> PortResult<()> {
    let xml_path = std::env::temp_dir().join("kotev-deliver-due.xml");
    fs::write(&xml_path, task_xml(exe, deliver_at)).map_err(|_| unavailable("task xml"))?;
    let status = Command::new("schtasks")
        .args(["/Create", "/TN", TASK_NAME, "/XML", &xml_path.to_string_lossy(), "/F"])
        .status()
        .map_err(|_| unavailable("task scheduler"))?;
    let _ = fs::remove_file(&xml_path);
    if status.success() { Ok(()) } else { Err(unavailable("task scheduler")) }
}

/// Deletes the per-user task. A task Windows no longer holds succeeds.
pub fn withdraw_task() -> PortResult<()> {
    let status = Command::new("schtasks")
        .args(["/Delete", "/TN", TASK_NAME, "/F"])
        .status()
        .map_err(|_| unavailable("task scheduler"))?;
    if status.success() {
        return Ok(());
    }
    let query = Command::new("schtasks").args(["/Query", "/TN", TASK_NAME]).status();
    match query {
        Ok(found) if !found.success() => Ok(()),
        _ => Err(unavailable("task scheduler")),
    }
}

fn notifier() -> PortResult<windows::UI::Notifications::ToastNotifier> {
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(AUMID))
        .map_err(|_| unavailable("toast notifier"))
}

fn scheduled_toasts(
    scheduled: &IVectorView<ScheduledToastNotification>,
) -> PortResult<Vec<ScheduledToastNotification>> {
    let size = scheduled.Size().map_err(|_| unavailable("list scheduled toasts"))?;
    let mut toasts = Vec::with_capacity(size as usize);
    for index in 0..size {
        toasts.push(scheduled.GetAt(index).map_err(|_| unavailable("list scheduled toasts"))?);
    }
    Ok(toasts)
}

fn windows_time(at: UtcMillis) -> DateTime {
    DateTime { UniversalTime: at.get().saturating_add(UNIX_TO_WINDOWS_MS).saturating_mul(10_000) }
}

fn toast_xml(body: &str) -> String {
    format!(
        "<toast><visual><binding template=\"ToastGeneric\"><text>KotevIQ</text><text>{}</text></binding></visual></toast>",
        escape_xml(body)
    )
}

fn task_xml(exe: &Path, deliver_at: UtcMillis) -> String {
    let start = utc_stamp(deliver_at);
    let command = escape_xml(&exe.to_string_lossy());
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-16\"?>\
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">\
<Triggers><TimeTrigger><StartBoundary>{start}</StartBoundary><Enabled>true</Enabled></TimeTrigger></Triggers>\
<Settings><WakeToRun>true</WakeToRun><StartWhenAvailable>true</StartWhenAvailable>\
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>\
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries></Settings>\
<Actions Context=\"Author\"><Exec><Command>{command}</Command><Arguments>--deliver-due</Arguments></Exec></Actions>\
</Task>"
    )
}

fn utc_stamp(at: UtcMillis) -> String {
    jiff::Timestamp::from_millisecond(at.get())
        .ok()
        .and_then(|stamp| {
            jiff::fmt::strtime::format("%Y-%m-%dT%H:%M:%SZ", &stamp.to_zoned_datetime(jiff::tz::TimeZone::UTC)).ok()
        })
        .unwrap_or_else(|| "1970-01-01T00:00:00Z".to_owned())
}

fn escape_xml(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn unavailable(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Unavailable, context)
}
