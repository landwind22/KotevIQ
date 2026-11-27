//! SMS route A: SMS Gateway for Android in Local Server mode on the office phone. KotevIQ posts
//! each message to the phone's API over the office network with Basic authentication.

use std::fmt;
use std::time::Duration;

use kotev_app::ports::{NotificationRoute, PortResult};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::tender::Channel;
use reqwest::Url;
use reqwest::blocking::Client;
use serde_json::json;

use crate::http::{base_url, client, expect_success, join, reference};
use crate::sms::{SmsCharset, compose_sms, e164};

pub struct SmsGatewayRoute {
    base: Url,
    username: String,
    /// From the OS keystore. Never logged and never put in an error.
    password: String,
    client: Client,
}

impl fmt::Debug for SmsGatewayRoute {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SmsGatewayRoute").field("base", &self.base.as_str()).finish_non_exhaustive()
    }
}

impl SmsGatewayRoute {
    /// `base_url` is the phone's local address, such as `http://192.168.1.20:8080`.
    pub fn new(base_url_text: &str, username: String, password: String, timeout: Duration) -> PortResult<Self> {
        Ok(Self {
            base: base_url(base_url_text, "SMS gateway address is not valid")?,
            username,
            password,
            client: client(timeout)?,
        })
    }

    /// The daily check: the phone answers its health endpoint.
    pub fn health(&self) -> PortResult<()> {
        let url = join(&self.base, &["health"])?;
        let request = self.client.get(url).basic_auth(&self.username, Some(&self.password));
        expect_success(request.send(), "SMS gateway health check failed").map(|_| ())
    }
}

impl NotificationRoute for SmsGatewayRoute {
    fn channel(&self) -> Channel {
        Channel::Sms
    }

    /// Sends one reminder to `recipient`, a phone number in E.164 form. Returns the gateway's
    /// message ID.
    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        let number = e164(recipient)?;
        let body = json!({
            "textMessage": { "text": compose_sms(payload, SmsCharset::Gsm7) },
            "phoneNumbers": [number],
        });
        let url = join(&self.base, &["message"])?;
        let request = self
            .client
            .post(url)
            .basic_auth(&self.username, Some(&self.password))
            .header(reqwest::header::CONTENT_TYPE, "application/json")
            .body(body.to_string());
        let reply = expect_success(request.send(), "SMS gateway send failed")?;
        reference(&reply, "SMS gateway reply is not valid")
    }
}
