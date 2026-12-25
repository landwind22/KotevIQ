//! SMS route B: a 3G or 4G USB modem on the Authority's PC, driven with AT commands in text
//! mode. It works with no network at all.
//!
//! The route talks to any `Read + Write` port. [`ModemRoute::open`] opens a named serial port
//! with the `serialport` crate (MPL-2.0) and sets its read timeout.

use std::fmt;
use std::io::{Read, Write};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use kotev_app::ports::{NotificationRoute, PortError, PortErrorKind, PortResult};
use kotev_domain::notification::ExternalPayload;
use kotev_domain::tender::Channel;

use crate::sms::{SmsCharset, compose_sms, e164};

/// The longest reply the route reads before it gives up on a modem that will not stop talking.
const MAX_REPLY_BYTES: usize = 4096;
/// Ends the message text after `AT+CMGS`.
const CTRL_Z: u8 = 0x1A;
/// USB modems commonly speak AT at this rate.
const MODEM_BAUD: u32 = 115_200;
/// Abandons a message after the `>` prompt.
const ESC: u8 = 0x1B;
const DEFAULT_EXCHANGE_DEADLINE: Duration = Duration::from_secs(30);

pub struct ModemRoute<P> {
    port: Mutex<P>,
    deadline: Duration,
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

/// Writes `command` and reads until the modem answers `OK` (or the prompt), or `deadline` passes.
fn exchange(port: &mut (impl Read + Write), command: &[u8], until: Until, deadline: Duration) -> PortResult<String> {
    port.write_all(command).and_then(|()| port.flush()).map_err(|_| unavailable("modem write failed"))?;
    let started = Instant::now();
    let mut reply = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        if started.elapsed() > deadline {
            return Err(unavailable("modem timed out"));
        }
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

impl ModemRoute<Box<dyn serialport::SerialPort>> {
    /// Opens `path` as a serial port, such as `/dev/ttyUSB0` or `COM3`.
    pub fn open(path: &str, timeout: Duration) -> PortResult<Self> {
        let path = path.trim();
        if path.is_empty() {
            return Err(PortError::new(PortErrorKind::Invalid, "modem port is empty"));
        }
        let port = serialport::new(path, MODEM_BAUD)
            .timeout(timeout)
            .open()
            .map_err(|_| unavailable("modem port could not be opened"))?;
        Ok(Self { port: Mutex::new(port), deadline: timeout })
    }
}

impl<P: Read + Write + Send> ModemRoute<P> {
    pub fn new(port: P) -> Self {
        Self { port: Mutex::new(port), deadline: DEFAULT_EXCHANGE_DEADLINE }
    }

    fn with_port<T>(&self, work: impl FnOnce(&mut P) -> PortResult<T>) -> PortResult<T> {
        let mut port = self.port.lock().map_err(|_| unavailable("modem port is unusable after a crash"))?;
        work(&mut port)
    }

    /// The daily check: the modem's signal quality from `AT+CSQ`, from 0 (-113 dBm or less) to
    /// 31 (-51 dBm or more). Fails when the modem reports no signal (99).
    pub fn signal(&self) -> PortResult<u8> {
        let deadline = self.deadline;
        self.with_port(|port| {
            let reply = exchange(port, b"AT+CSQ\r", Until::Ok, deadline)?;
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
        let deadline = self.deadline;
        self.with_port(|port| {
            exchange(port, b"ATE0\r", Until::Ok, deadline)?;
            exchange(port, b"AT+CMGF=1\r", Until::Ok, deadline)?;
            exchange(port, b"AT+CSCS=\"IRA\"\r", Until::Ok, deadline)?;
            exchange(port, format!("AT+CMGS=\"{number}\"\r").as_bytes(), Until::Prompt, deadline)?;
            let mut body = text.into_bytes();
            body.push(CTRL_Z);
            let reply = exchange(port, &body, Until::Ok, deadline).inspect_err(|_| {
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

#[cfg(test)]
mod tests {
    use super::*;

    struct TricklingPort;

    impl Read for TricklingPort {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            std::thread::sleep(Duration::from_millis(5));
            if let Some(first) = buf.first_mut() {
                *first = b'X';
                Ok(1)
            } else {
                Ok(0)
            }
        }
    }

    impl Write for TricklingPort {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn route_b_exchange_stops_when_a_trickling_modem_exceeds_the_deadline() {
        let route = ModemRoute { port: Mutex::new(TricklingPort), deadline: Duration::from_millis(20) };
        let err = route.signal().expect_err("trickling modem must time out");
        assert_eq!(err.kind, PortErrorKind::Unavailable);
    }
}
