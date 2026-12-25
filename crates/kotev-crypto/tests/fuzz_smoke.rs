//! Untrusted envelope bytes must not panic the verifier.
#![allow(clippy::unwrap_used, reason = "a panic in a test is a failed assertion")]

use kotev_app::ports::PortResult;
use kotev_crypto::DeviceDirectory;
use kotev_crypto::device::DevicePublic;
use kotev_crypto::envelope;
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};

struct NoDevices;

impl DeviceDirectory for NoDevices {
    fn device(&self, _device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        Ok(None)
    }
}

#[test]
fn fuzz_sync_envelope_bytes_never_panic() {
    let pack = WorkpackId::from_bytes([0x11; 32]);
    let event = EventId::from_bytes([0x22; 32]);
    for n in 0..64 {
        let bytes = vec![n; usize::from(n) * 17];
        let _ = envelope::verify(&bytes, pack, event, &NoDevices);
    }
    let _ = envelope::verify(b"{not an envelope}", pack, event, &NoDevices);
}
