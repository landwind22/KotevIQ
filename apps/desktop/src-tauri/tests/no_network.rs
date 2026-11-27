//! The control for the privacy check: inside the merge gate's network namespace, no outbound
//! connection can be made, so a suite that passes there needed no network. It is ignored by
//! default because outside the namespace it would reach the internet, which tests never do.
#![allow(clippy::unwrap_used, clippy::expect_used, reason = "a panic in a test is a failed assertion")]

use std::io::ErrorKind;
use std::net::TcpStream;
use std::time::Duration;

#[test]
#[ignore = "run only inside the no-network namespace, with the command in ADR-0023"]
fn control_an_outbound_connection_fails_inside_the_namespace() {
    let outside = "1.1.1.1:443".parse().unwrap();
    let error = TcpStream::connect_timeout(&outside, Duration::from_secs(3)).expect_err("connected: the network is up");
    assert_eq!(error.kind(), ErrorKind::NetworkUnreachable, "{error}");
}
