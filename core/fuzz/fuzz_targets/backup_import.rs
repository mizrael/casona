#![no_main]

use casona::backup::{FORMAT, Report, import};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&format, plain)) = data.split_first() else {
        return;
    };
    let format = u32::from(format) % (FORMAT + 2);
    let _ = import(plain, format, &mut Report::default());
});
