use super::{Addresses, LONGEST_LINE, compile};

fn addresses() -> Addresses {
    let pattern = r"on port (?P<port>\d+)(?: \((?P<scheme>\w+)\))?(?: under '(?P<path>[^']*)')?";
    Addresses::new(vec![compile(pattern).expect("pattern")])
}

#[test]
fn addresses_are_found_in_whole_lines() {
    let mut found = addresses();
    assert!(!found.push("stdout", "started on po"));
    assert!(!found.push("stderr", "rt 1\n"), "another stream");
    assert!(!found.push("stdout", "rt 80"), "the port may go on");
    assert!(found.push("stdout", "81 (http) under '/shop/'\nmore"));
    assert!(found.push("stdout", "\non port 8443 (https) under ''\r\n"));
    assert!(!found.push("stdout", "on port 8443 (https)\n"), "known");
    assert_eq!(
        found.found(),
        ["http://localhost:8081/shop", "https://localhost:8443"]
    );
}

#[test]
fn what_is_no_port_is_left_out() {
    let mut found = addresses();
    assert!(!found.push("stdout", "on port 0\non port 99999\n"));
    let long = "\u{e9}".repeat(LONGEST_LINE);
    assert!(!found.push("stdout", &format!("{long} on port 80\n")));
    assert!(found.push("stdout", "on port 80\n"), "the next line counts");
    assert!(!Addresses::default().push("stdout", "on port 80\n"));
}

#[test]
fn a_pattern_names_the_port() {
    assert!(compile("port (\\d+)").is_err());
    assert!(compile("(?P<port>").is_err());
}
