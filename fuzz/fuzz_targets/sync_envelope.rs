#![no_main]

use kotev_crypto::device::DevicePublic;
use kotev_crypto::envelope;
use kotev_crypto::{DeviceDirectory, PortResult};
use kotev_domain::ids::{DeviceId, EventId, WorkpackId};
use libfuzzer_sys::fuzz_target;

struct NoDevices;

impl DeviceDirectory for NoDevices {
    fn device(&self, _device_id: DeviceId) -> PortResult<Option<DevicePublic>> {
        Ok(None)
    }
}

fuzz_target!(|data: &[u8]| {
    let pack = WorkpackId::from_bytes([0x11; 32]);
    let event = EventId::from_bytes([0x22; 32]);
    let _ = envelope::verify(data, pack, event, &NoDevices);
});
