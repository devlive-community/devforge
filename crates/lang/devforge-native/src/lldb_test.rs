use super::*;

fn debugged() -> Debugged {
    Debugged {
        program: "/work/app".into(),
        args: vec!["a b".into()],
        cwd: "/work".into(),
        commands: vec!["version".into()],
        ..Debugged::default()
    }
}

#[test]
fn only_the_launch_is_told_what_was_built() {
    let other = json!({ "seq": 1, "type": "request", "command": "initialize", "arguments": {} });
    assert_eq!(told(&debugged(), other.clone()), other);
    let launch = json!({ "seq": 2, "type": "request", "command": "launch",
        "arguments": { "port": 4000 } });
    assert_eq!(
        told(&debugged(), launch)["arguments"],
        json!({ "program": "/work/app", "args": ["a b"], "cwd": "/work",
            "initCommands": ["version"] })
    );
}

fn said() -> Vec<u8> {
    let mut said = Vec::new();
    for message in [
        json!({ "type": "event", "event": "output",
            "body": { "category": "stdout", "output": "test a ... " } }),
        json!({ "type": "event", "event": "output",
            "body": { "category": "console", "output": "Launched" } }),
        json!({ "type": "event", "event": "exited", "body": { "exitCode": 7 } }),
        json!({ "type": "event", "event": "terminated" }),
        json!({ "type": "event", "event": "late" }),
    ] {
        write_message(&mut said, &message).expect("written");
    }
    said
}

fn passed_on(bytes: &[u8]) -> usize {
    let mut from = bytes;
    std::iter::from_fn(|| read_message(&mut from).expect("read")).count()
}

#[test]
fn what_the_program_writes_can_be_taken_out() {
    let (mut ide, mut seen) = (Vec::new(), String::new());
    let code = hear(&said()[..], &mut ide, Some(&mut |text| seen.push_str(text)));
    assert_eq!((code, &*seen, passed_on(&ide)), (Some(7), "test a ... ", 3));
    let mut ide = Vec::new();
    assert_eq!(hear(&said()[..], &mut ide, None), Some(7));
    assert_eq!(passed_on(&ide), 4);
}
