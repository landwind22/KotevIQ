#![cfg(target_os = "linux")]
//! Privacy NFR: a local tender walk opens no non-loopback socket.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

mod common;

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::net::{TcpStream, ToSocketAddrs};

use common::{Team, open_tender};

#[test]
fn privacy_nfr_a_local_tender_walk_opens_no_non_loopback_socket() {
    let before = process_non_loopback_sockets();
    let team = Team::enrolled();
    let wp = open_tender(&team);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("ITT.md");
    fs::write(&path, "4.1 The contractor shall submit a valid ISO 14001 environmental certificate.\n").unwrap();
    team.authority.app().ingest_tender_file_view(wp, &path, None).unwrap();
    let _ = team.authority.app().interrogate_tender_view(wp, "ISO 14001").unwrap();
    let after = process_non_loopback_sockets();
    let opened: Vec<_> = after.difference(&before).cloned().collect();
    assert!(opened.is_empty(), "non-loopback sockets opened during the local walk: {opened:?}");
}

#[test]
fn privacy_nfr_the_watch_sees_a_socket_that_leaves_this_pc() {
    let before = process_non_loopback_sockets();
    let reached = ("1.1.1.1", 443)
        .to_socket_addrs()
        .ok()
        .and_then(|mut addrs| addrs.next())
        .and_then(|addr| TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(400)).ok());
    if reached.is_none() {
        // The control needs a network. The no-network gate still runs the local walk above.
        return;
    }
    let after = process_non_loopback_sockets();
    assert!(after.difference(&before).next().is_some(), "the watch must notice a connection that leaves this PC");
}

/// Sockets this process holds whose remote address is not loopback.
fn process_non_loopback_sockets() -> BTreeSet<String> {
    let inodes = socket_inodes();
    let mut found = BTreeSet::new();
    for table in ["/proc/self/net/tcp", "/proc/self/net/tcp6"] {
        let Ok(text) = fs::read_to_string(table) else { continue };
        for line in text.lines().skip(1) {
            let cols: Vec<_> = line.split_whitespace().collect();
            if cols.len() < 10 {
                continue;
            }
            let remote = cols[2];
            let inode = cols[9];
            if !inodes.contains(inode) {
                continue;
            }
            if remote.starts_with("0100007F:") || remote.starts_with("00000000000000000000000001000000:") {
                continue;
            }
            if remote.ends_with(":0000") {
                continue;
            }
            found.insert(format!("{table}:{remote}"));
        }
    }
    found
}

fn socket_inodes() -> HashSet<String> {
    let mut inodes = HashSet::new();
    let Ok(entries) = fs::read_dir("/proc/self/fd") else { return inodes };
    for entry in entries.flatten() {
        let Ok(target) = fs::read_link(entry.path()) else { continue };
        let text = target.to_string_lossy();
        if let Some(inode) = text.strip_prefix("socket:[").and_then(|rest| rest.strip_suffix(']')) {
            inodes.insert(inode.to_owned());
        }
    }
    inodes
}
