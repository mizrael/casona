#![no_main]

use libfuzzer_sys::fuzz_target;
use sha2::{Digest, Sha256};

fuzz_target!(|data: &[u8]| {
    let mut file = b"CASONA-BACKUP\n".to_vec();
    file.extend_from_slice(data);
    let sum = Sha256::digest(&file);
    file.extend_from_slice(&sum);
    let _ = casona::backup::open(&file, "fuzzing passphrase 0123");
});
