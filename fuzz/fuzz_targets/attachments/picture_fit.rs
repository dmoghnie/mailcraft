//! A picture fitted to send to a model that sees pictures (`mailcraft_net::ai::fit_picture`):
//! whatever the file holds, reading it ends without a crash, and one drawn smaller is a JPEG no
//! bigger than a model takes.
#![no_main]

use libfuzzer_sys::fuzz_target;
use mailcraft_net::ai::{Fitted, fit_picture};

fuzz_target!(|data: &[u8]| {
    if let Fitted::Smaller(jpeg) = fit_picture(data) {
        assert!(jpeg.starts_with(&[0xff, 0xd8]) && jpeg.len() <= 5 << 20, "a JPEG a model takes");
    }
});
