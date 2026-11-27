//! Phone push through the organisation's self-hosted ntfy server.
//!
//! [`NtfyRoute::send`] delivers now. [`NtfyRoute::schedule`] stages a reminder on the server
//! with scheduled delivery, so it still fires when the Authority's PC is off (layer 4), and
//! [`NtfyRoute::cancel`] withdraws it by its sequence ID when the deadline moves. The server
//! accepts a delay of at most 3 days by default (`message-delay-limit`); raise that limit to
//! stage reminders further ahead.

use std::fmt;
use std::time::Duration;

use kotev_app::ports::{NotificationRoute, PortError, PortErrorKind, PortResult};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::tender::Channel;
use kotev_domain::time::UtcMillis;
use reqwest::Url;
use reqwest::blocking::{Client, RequestBuilder};

use crate::http::{base_url, client, expect_success, join, reference, status_kind};
use crate::{at_instant, one_line, sentence};

pub struct NtfyRoute {
    base: Url,
    access_token: Option<String>,
    client: Client,
}

impl fmt::Debug for NtfyRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NtfyRoute").field("base", &self.base.as_str()).finish_non_exhaustive()
    }
}

/// A topic or sequence ID: letters, digits, `-` and `_`, at most 64 characters (ntfy's rule
/// for topics). It also keeps the value a single URL path segment.
fn name<'a>(value: &'a str, context: &'static str) -> PortResult<&'a str> {
    let valid =
        (1..=64).contains(&value.len()) && value.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if valid { Ok(value) } else { Err(PortError::new(PortErrorKind::Invalid, context)) }
}

impl NtfyRoute {
    /// `base_url` is the server, such as `https://ntfy.office.example`. `access_token` is an
    /// ntfy access token when the server requires one.
    pub fn new(base_url_text: &str, access_token: Option<String>, timeout: Duration) -> PortResult<Self> {
        Ok(Self {
            base: base_url(base_url_text, "ntfy server address is not valid")?,
            access_token,
            client: client(timeout)?,
        })
    }

    fn authorised(&self, request: RequestBuilder) -> RequestBuilder {
        match &self.access_token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    fn publish(&self, topic: &str, payload: &ExternalPayload, staged: Option<(UtcMillis, &str)>) -> PortResult<String> {
        let url = join(&self.base, &[name(topic, "ntfy topic is not valid")?])?;
        let body = sentence(&one_line(&payload.tender_title), payload);
        let mut request = self.authorised(self.client.post(url)).header("X-Title", "KotevIQ").header("X-Priority", "4");
        if let Some((deliver_at, sequence_id)) = staged {
            let seconds = deliver_at.get().div_euclid(1000);
            request = request
                .header("X-Delay", seconds.to_string())
                .header("X-Sequence-ID", name(sequence_id, "ntfy sequence ID is not valid")?);
        }
        let reply = expect_success(request.body(body).send(), "ntfy publish failed")?;
        reference(&reply, "ntfy reply is not valid")
    }

    /// Stages a reminder for delivery at `deliver_at`, tagged with `sequence_id` (use the
    /// notification ID) so it can be withdrawn. The days remaining are counted from
    /// `deliver_at`, so the message reads right when it arrives. Staging the same sequence ID
    /// again replaces the earlier message on the server.
    pub fn schedule(
        &self,
        topic: &str,
        payload: &ExternalPayload,
        deliver_at: UtcMillis,
        sequence_id: &str,
    ) -> PortResult<String> {
        self.publish(topic, &at_instant(payload, deliver_at), Some((deliver_at, sequence_id)))
    }

    /// Withdraws a staged reminder. Withdrawing one the server no longer holds succeeds, so a
    /// replan that runs twice converges.
    pub fn cancel(&self, topic: &str, sequence_id: &str) -> PortResult<()> {
        let url = join(
            &self.base,
            &[name(topic, "ntfy topic is not valid")?, name(sequence_id, "ntfy sequence ID is not valid")?],
        )?;
        let sent = self.authorised(self.client.delete(url)).send();
        match sent {
            Ok(response) if response.status().is_success() => Ok(()),
            Ok(response) if status_kind(response.status()) == PortErrorKind::NotFound => Ok(()),
            Ok(response) => Err(PortError::new(status_kind(response.status()), "ntfy cancel failed")),
            Err(_) => Err(PortError::new(PortErrorKind::Unavailable, "ntfy cancel failed")),
        }
    }

    /// The daily check: the server reports itself healthy.
    pub fn health(&self) -> PortResult<()> {
        #[derive(serde::Deserialize)]
        struct Health {
            healthy: bool,
        }
        let url = join(&self.base, &["v1", "health"])?;
        let reply = expect_success(self.authorised(self.client.get(url)).send(), "ntfy health check failed")?;
        let health: Health = serde_json::from_slice(&reply)
            .map_err(|_| PortError::new(PortErrorKind::Corrupt, "ntfy health reply is not valid"))?;
        if health.healthy { Ok(()) } else { Err(PortError::new(PortErrorKind::Unavailable, "ntfy reports unhealthy")) }
    }
}

impl NotificationRoute for NtfyRoute {
    fn channel(&self) -> Channel {
        Channel::Push
    }

    /// Publishes one reminder now to `recipient`, an ntfy topic. Returns the message ID.
    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        self.publish(recipient, payload, None)
    }
}
