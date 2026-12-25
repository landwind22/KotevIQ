#![no_main]

use kotev_worker_client::check_reply_line;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let _ = check_reply_line(data);
});
