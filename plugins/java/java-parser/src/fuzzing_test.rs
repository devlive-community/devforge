use super::{check_lex, check_parse, check_reparse};

/// A small, repeatable source of numbers.
struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0 >> 33
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

/// Java to start from: a fuzzer finds its way to such text through its corpus.
const SEED: &str = "package p;\nimport a.*;\n/** D. */\npublic class A<T> {\n  int x = 1;\n  \
                    void m(int a) {\n    if (a > 0) { x += a; } else return;\n    \
                    var s = switch (a) { case 1 -> \"one\"; default -> { yield \"\"\"\n      \
                    many\n      \"\"\"; } };\n    Runnable r = () -> m(a - 1);\n  }\n}\n";

/// `SEED` with a few bytes changed, inserted or removed, as a fuzzer mutates.
fn mutated(rng: &mut Lcg) -> Vec<u8> {
    let mut bytes = SEED.as_bytes().to_vec();
    for _ in 0..rng.below(6) {
        let at = rng.below(bytes.len() + 1);
        let alphabet = b"{}()[];\"'/*\\u<>=.\n x09";
        let byte = alphabet[rng.below(alphabet.len())];
        match rng.below(3) {
            0 if at < bytes.len() => bytes[at] = byte,
            1 => bytes.insert(at, byte),
            _ if at < bytes.len() => {
                bytes.remove(at);
            }
            _ => {}
        }
    }
    bytes
}

#[test]
fn the_fuzz_checks_hold_for_random_and_mutated_input() {
    let mut rng = Lcg(5);
    for round in 0..1500 {
        let bytes: Vec<u8> = if round % 3 == 0 {
            (0..rng.below(200)).map(|_| rng.next() as u8).collect()
        } else {
            mutated(&mut rng)
        };
        let text = String::from_utf8_lossy(&bytes);
        check_lex(&text);
        check_parse(&text);
        let mut data: Vec<u8> = (0..4).map(|_| rng.next() as u8).collect();
        data.extend_from_slice(&bytes);
        check_reparse(&data);
    }
}

#[test]
fn the_fuzz_checks_take_any_bytes() {
    // Too short for an edit, empty text, an edit past the end, invalid UTF-8.
    for data in [
        &b""[..],
        b"ab",
        b"\xff\xff\x07\x03",
        b"\xff\xff\x07\x03\xc3(",
        b"\0\0\0\0{",
    ] {
        check_reparse(data);
        check_parse(&String::from_utf8_lossy(data));
        check_lex(&String::from_utf8_lossy(data));
    }
}
