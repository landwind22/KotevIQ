//! SMS route B: a 3G or 4G USB modem on the Authority's PC, driven with AT commands in text
//! mode. It works with no network at all.
//!
//! shortcut: the route talks to any `Read + Write` port, which a modem simulator implements in
//! the tests. Opening a real serial port (the `serialport` crate, MPL-2.0) and setting its read
//! timeout is a later step; until then the shell has no way to construct this route on a PC.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Mutex;

use kotev_app::ports::{NotificationRoute, PortError, PortErrorKind, PortResult};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::tender::Channel;

use crate::sms::{SmsCharset, compose_sms, e164};

/// The longest reply the route reads before it gives up on a modem that will not stop talking.
const MAX_REPLY_BYTES: usize = 4096;
/// Ends the message text after `AT+CMGS`.
const CTRL_Z: u8 = 0x1A;
/// Abandons a message after the `>` prompt.
const ESC: u8 = 0x1B;

pub struct ModemRoute<P> {
    port: Mutex<P>,
}

impl<P> fmt::Debug for ModemRoute<P> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModemRoute").finish_non_exhaustive()
    }
}

fn unavailable(context: &'static str) -> PortError {
    PortError::new(PortErrorKind::Unavailable, context)
}

/// What ends a reply: the final result code, or the `> ` prompt for the message text.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Until {
    Ok,
    Prompt,
}

/// Writes `command` and reads until the modem answers `OK` (or the prompt). Returns the reply.
fn exchange(port: &mut (impl Read + Write), command: &[u8], until: Until) -> PortResult<String> {
    port.write_all(command).and_then(|()| port.flush()).map_err(|_| unavailable("modem write failed"))?;
    let mut reply = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        let read = port.read(&mut chunk).map_err(|_| unavailable("modem did not answer"))?;
        if read == 0 {
            return Err(unavailable("modem closed the port"));
        }
        reply.extend_from_slice(chunk.get(..read).unwrap_or_default());
        if reply.len() > MAX_REPLY_BYTES {
            return Err(PortError::new(PortErrorKind::Corrupt, "modem reply is too long"));
        }
        let text = String::from_utf8_lossy(&reply);
        if until == Until::Prompt && text.contains("> ") {
            return Ok(text.into_owned());
        }
        // Only whole lines count, so a reply split across reads is never misread.
        let complete = text.rfind(['\r', '\n']).map_or("", |end| &text[..end]);
        for line in complete.split(['\r', '\n']).map(str::trim) {
            if line == "OK" {
                return Ok(text.into_owned());
            }
            if line == "ERROR" || line.starts_with("+CMS ERROR") || line.starts_with("+CME ERROR") {
                return Err(unavailable("modem refused the command"));
            }
        }
    }
}

impl<P: Read + Write + Send> ModemRoute<P> {
    pub fn new(port: P) -> Self {
        Self { port: Mutex::new(port) }
    }

    fn with_port<T>(&self, work: impl FnOnce(&mut P) -> PortResult<T>) -> PortResult<T> {
        let mut port = self.port.lock().map_err(|_| unavailable("modem port is unusable after a crash"))?;
        work(&mut port)
    }

    /// The daily check: the modem's signal quality from `AT+CSQ`, from 0 (-113 dBm or less) to
    /// 31 (-51 dBm or more). Fails when the modem reports no signal (99).
    pub fn signal(&self) -> PortResult<u8> {
        self.with_port(|port| {
            let reply = exchange(port, b"AT+CSQ\r", Until::Ok)?;
            let rssi = reply
                .lines()
                .find_map(|line| line.trim().strip_prefix("+CSQ:"))
                .and_then(|values| values.split(',').next())
                .and_then(|rssi| rssi.trim().parse::<u8>().ok())
                .ok_or(PortError::new(PortErrorKind::Corrupt, "modem signal reply is not valid"))?;
            match rssi {
                0..=31 => Ok(rssi),
                99 => Err(unavailable("modem has no signal")),
                _ => Err(PortError::new(PortErrorKind::Corrupt, "modem signal reply is not valid")),
            }
        })
    }
}

impl<P: Read + Write + Send> NotificationRoute for ModemRoute<P> {
    fn channel(&self) -> Channel {
        Channel::Sms
    }

    /// Sends one reminder to `recipient`, a phone number in E.164 form, which is checked before
    /// it reaches the command line. Returns the message reference from `+CMGS`.
    fn send(&self, recipient: &str, payload: &ExternalPayload) -> PortResult<String> {
        let number = e164(recipient)?;
        // Printable ASCII only: no byte of the text can end or abort the message early.
        let text = compose_sms(payload, SmsCharset::Ascii);
        self.with_port(|port| {
            exchange(port, b"ATE0\r", Until::Ok)?;
            exchange(port, b"AT+CMGF=1\r", Until::Ok)?;
            exchange(port, b"AT+CSCS=\"IRA\"\r", Until::Ok)?;
            exchange(port, format!("AT+CMGS=\"{number}\"\r").as_bytes(), Until::Prompt)?;
            let mut body = text.into_bytes();
            body.push(CTRL_Z);
            let reply = exchange(port, &body, Until::Ok).inspect_err(|_| {
                // Best effort: leave the modem ready for the next command.
                let _ = port.write_all(&[ESC]);
            })?;
            let reference = reply
                .lines()
                .find_map(|line| line.trim().strip_prefix("+CMGS:"))
                .map(str::trim)
                .filter(|mr| !mr.is_empty() && mr.len() <= 8 && mr.bytes().all(|b| b.is_ascii_digit()))
                .ok_or(PortError::new(PortErrorKind::Corrupt, "modem did not confirm the message"))?;
            Ok(reference.to_owned())
        })
    }
}
