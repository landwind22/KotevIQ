//! Email reminders through the organisation's own SMTP account (FR-31).

use std::fmt;
use std::time::Duration;

use kotev_app::ports::{NotificationRoute, PortError, PortErrorKind, PortResult};
use kotev_domain::notification::{ACTION_NEEDED, ExternalPayload};
use kotev_domain::tender::Channel;
use lettre::message::Mailbox;
use lettre::message::header::ContentType;
use lettre::transport::smtp::authentication::Credentials;
use lettre::transport::smtp::client::{Tls, TlsParameters};
use lettre::{Message, SmtpTransport, Transport};

use crate::{days_left, one_line, when};

/// The subject and plain-text body of one reminder email.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailText {
    pub subject: String,
    pub body: String,
}

/// The reminder as an email: the three allowed fields and the fixed phrase, nothing else (C-12).
pub fn compose_email(payload: &ExternalPayload) -> EmailText {
    let title = one_line(&payload.tender_title);
    let when = when(&payload.deadline);
    let left = days_left(payload.days_remaining);
    EmailText {
        subject: format!("KotevIQ: {title} closes {when}, {left}"),
        body: format!("{title}\nCloses: {when}\n{left}\n\n{ACTION_NEEDED}.\n"),
    }
}

/// How the connection to the mail server is protected.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmtpSecurity {
    /// TLS from the first byte, usually port 465.
    ImplicitTls,
    /// STARTTLS, required before authentication, usually port 587.
    StartTls,
    /// No encryption. Accepted only for a server on this PC's loopback address, given as an IP
    /// literal such as `127.0.0.1`, because the password would otherwise cross the network in
    /// the clear.
    LoopbackPlaintext,
}

/// The organisation's mail account. The password comes from the OS keystore.
#[derive(Clone)]
pub struct SmtpConfig {
    pub host: String,
    pub port: u16,
    pub security: SmtpSecurity,
    pub username: String,
    pub password: String,
    /// The sender address, such as "KotevIQ <bids@example.com>".
    pub from: String,
    pub timeout: Duration,
}

impl fmt::Debug for SmtpConfig {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpConfig").field("port", &self.port).field("security", &self.security).finish_non_exhaustive()
    }
}

pub struct SmtpRoute {
    transport: SmtpTransport,
    from: Mailbox,
}

impl fmt::Debug for SmtpRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmtpRoute").finish_non_exhaustive()
    }
}

impl SmtpRoute {
    pub fn new(config: SmtpConfig) -> PortResult<Self> {
        let invalid = |context| PortError::new(PortErrorKind::Invalid, context);
        let from: Mailbox = config.from.parse().map_err(|_| invalid("sender address is not valid"))?;
        let tls = |host: &str| TlsParameters::new(host.to_owned()).map_err(|_| invalid("TLS settings are not valid"));
        let builder = match config.security {
            SmtpSecurity::ImplicitTls => {
                SmtpTransport::builder_dangerous(&config.host).tls(Tls::Wrapper(tls(&config.host)?))
            }
            SmtpSecurity::StartTls => {
                SmtpTransport::builder_dangerous(&config.host).tls(Tls::Required(tls(&config.host)?))
            }
            SmtpSecurity::LoopbackPlaintext => {
                // An IP literal only: a hosts file decides where the name `localhost` points.
                let loopback = config.host.parse::<std::net::IpAddr>().is_ok_and(|ip| ip.is_loopback());
                if !loopback {
                    return Err(PortError::new(PortErrorKind::Denied, "plaintext SMTP is allowed only on loopback"));
                }
                SmtpTransport::builder_dangerous(&config.host).tls(Tls::None)
            }
        };
        let transport = builder
            .port(config.port)
            .timeout(Some(config.timeout))
            .credentials(Credentials::new(config.username, config.password))
            .build();
        Ok(Self { transport, from })
    }

    /// The daily check: the server answers, the TLS handshake and the login succeed.
    pub fn health(&self) -> PortResult<()> {
        match self.transport.test_connection() {
            Ok(true) => Ok(()),
            Ok(false) | Err(_) => Err(PortError::new(PortErrorKind::Unavailable, "mail server check failed")),
        }
    }
}

impl NotificationRoute for SmtpRoute {
    fn channel(&self) -> Channel {
        Channel::Email
    }

    /// Sends one reminder to `recipient`, an email address. Returns the server's reply to the
    /// message, which usually holds its queue ID.
    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        let to: Mailbox =
            recipient.parse().map_err(|_| PortError::new(PortErrorKind::Invalid, "recipient address is not valid"))?;
        let text = compose_email(payload);
        let message = Message::builder()
            .from(self.from.clone())
            .to(to)
            .subject(text.subject)
            .header(ContentType::TEXT_PLAIN)
            .body(text.body)
            .map_err(|_| PortError::new(PortErrorKind::Invalid, "email could not be built"))?;
        let response = self.transport.send(&message).map_err(|err| {
            let kind = if err.is_permanent() { PortErrorKind::Denied } else { PortErrorKind::Unavailable };
            PortError::new(kind, "mail server refused or did not answer")
        })?;
        let reply: String = response.message().collect::<Vec<_>>().join(" ");
        Ok(reply.chars().filter(|c| !c.is_control()).take(128).collect())
    }
}
