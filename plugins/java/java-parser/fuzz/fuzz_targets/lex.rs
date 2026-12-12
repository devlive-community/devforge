//! The lexer covers any text exactly.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    devforge_java_parser::fuzzing::check_lex(&String::from_utf8_lossy(data));
});
