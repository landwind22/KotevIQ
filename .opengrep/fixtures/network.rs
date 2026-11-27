// Fixture for .opengrep/rules/network.yaml. Not compiled.

// ruleid: kotev-network-outside-allowed-crates
use reqwest::blocking::Client;

// ruleid: kotev-network-outside-allowed-crates
use std::net::TcpStream;

// ruleid: kotev-network-outside-allowed-crates
use std::{io, net::UdpSocket};

// ok: kotev-network-outside-allowed-crates
use std::io::Read;

fn send() {
    // ruleid: kotev-network-outside-allowed-crates
    let mail = lettre::Message::builder();
    // ruleid: kotev-network-outside-allowed-crates
    let body = ureq::get("http://127.0.0.1:1/").call();
    // ruleid: kotev-network-outside-allowed-crates
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0");
    // ok: kotev-network-outside-allowed-crates
    let reqwest_count = 3;
    // ok: kotev-network-outside-allowed-crates
    let netmask = my::net_util::mask();
}
