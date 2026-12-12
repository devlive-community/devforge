//! The parser keeps every byte of any text, without a panic.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    devforge_java_parser::fuzzing::check_parse(&String::from_utf8_lossy(data));
});
