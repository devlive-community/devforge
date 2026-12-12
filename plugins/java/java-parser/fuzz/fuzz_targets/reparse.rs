//! Parsing again after an edit gives what a full parse of the edited text gives.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    devforge_java_parser::fuzzing::check_reparse(data);
});
