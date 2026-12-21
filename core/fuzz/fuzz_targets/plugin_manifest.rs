#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok((manifest, setup, events)) = casona::plugins::parse_manifest(data) {
        let _ = casona::about::about(&manifest);
        let _ = setup.is_valid(&manifest.setup);
        for (name, validator) in &events {
            let _ = validator.is_valid(&manifest.events[name]);
        }
    }
});
