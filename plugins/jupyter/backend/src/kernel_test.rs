use super::*;
use crate::kernels::of_python;

/// The first interpreter of this computer with `ipykernel`.
fn python() -> Option<kernels::Kernel> {
    let all = devforge_pythons::all(&|name| std::env::var(name).ok());
    let mut kernels = all.iter().filter_map(|(_, program)| of_python(program));
    kernels.find(|kernel| kernel.ready)
}

fn done(heard: &Receiver<Said>, cell: &str) -> (Vec<Said>, String) {
    let mut before = Vec::new();
    loop {
        let said = heard.recv_timeout(Duration::from_secs(30)).expect("news");
        match said {
            Said::Done { cell: of, status } if of == cell => return (before, status),
            Said::Busy(_) => {}
            other => before.push(other),
        }
    }
}

/// With the real kernel of this computer, when there is one.
#[test]
fn cells_run_in_a_real_kernel() {
    let Some(spec) = python() else {
        return;
    };
    let dir = tempfile::tempdir().expect("dir");
    let (tell, heard) = channel();
    let tell = Mutex::new(tell);
    let listener = move |said| drop(lock(&tell).send(said));
    let kernel = Kernel::start(&spec, dir.path(), &|| false, listener).expect("started");
    assert_eq!(kernel.info["language_info"]["name"], "python");

    kernel
        .run("a", "print('one')\nx = 20\nx + 1")
        .expect("sent");
    let (said, status) = done(&heard, "a");
    assert_eq!(status, "ok");
    assert_eq!(
        said[0],
        Said::Began {
            cell: "a".into(),
            count: json!(1)
        }
    );
    let outputs: Vec<&Value> = said
        .iter()
        .filter_map(|said| match said {
            Said::Output { output, .. } => Some(output),
            _ => None,
        })
        .collect();
    assert_eq!(
        *outputs[0],
        json!({ "output_type": "stream", "name": "stdout", "text": "one\n" })
    );
    assert_eq!(outputs[1]["data"]["text/plain"], "21");
    assert_eq!(outputs[1]["output_type"], "execute_result");

    let answer = kernel.complete("é = 1; imp", 10).expect("completions");
    assert_eq!(
        (&answer["cursor_start"], &answer["cursor_end"]),
        (&json!(7), &json!(10))
    );
    assert!(
        answer["matches"]
            .as_array()
            .expect("matches")
            .contains(&json!("import"))
    );

    kernel
        .run(
            "v",
            "import math\nnames = ['a', 'é']\ndef f(): pass\n_own = 1",
        )
        .expect("sent");
    done(&heard, "v");
    let variables = kernel.variables().expect("variables");
    let one = |name: &str, kind: &str, size: &str, value: &str| json!({ "name": name, "kind": kind, "size": size, "value": value });
    let wanted = [
        one("names", "list", "2", "['a', 'é']"),
        one("x", "int", "", "20"),
    ];
    assert_eq!(variables, json!({ "variables": wanted, "more": 0 }));

    kernel
        .run("b", "print(input('who? ') + '!')")
        .expect("sent");
    loop {
        let said = heard.recv_timeout(Duration::from_secs(30)).expect("news");
        if let Said::Asks { prompt, secret, .. } = said {
            assert_eq!((prompt.as_str(), secret), ("who? ", false));
            break;
        }
    }
    kernel.answer("me").expect("answered");
    assert_eq!(done(&heard, "b").1, "ok");

    // One that fails stops those after it.
    kernel
        .run("c", "import time\ntime.sleep(60)")
        .expect("sent");
    kernel.run("d", "print('never')").expect("sent");
    loop {
        if let Said::Began { .. } = heard.recv_timeout(Duration::from_secs(30)).expect("news") {
            break;
        }
    }
    std::thread::sleep(Duration::from_millis(300));
    assert!(kernel.is_busy());
    kernel.interrupt().expect("interrupted");
    let (said, status) = done(&heard, "c");
    assert_eq!(status, "error");
    let error = |said: &Said| matches!(said, Said::Output { output, .. } if output["ename"] == "KeyboardInterrupt");
    assert!(said.iter().any(error), "{said:?}");
    assert_eq!(done(&heard, "d").1, "aborted");

    let folder = kernel.folder.clone();
    kernel.run("e", "import os\nos._exit(3)").expect("sent");
    while heard.recv_timeout(Duration::from_secs(30)).expect("news") != Said::Gone {}
    drop(kernel);
    assert!(!folder.exists());
}

#[test]
fn why_a_kernel_did_not_start_is_told() {
    let program = std::env::current_exe().expect("this test");
    let spec = kernels::Kernel {
        // Says that it knows no such option, and ends.
        argv: vec![program.display().to_string(), "--no-such-option".into()],
        ..kernels::Kernel::default()
    };
    let dir = tempfile::tempdir().expect("dir");
    let error = Kernel::start(&spec, dir.path(), &|| false, |_| {}).expect_err("no kernel");
    assert_eq!(error.code().to_string(), "jupyter.kernel-failed");
    assert!(error.to_string().contains("no-such-option"), "{error}");
    let spec = kernels::Kernel {
        argv: vec!["devforge-no-such-kernel".into()],
        ..kernels::Kernel::default()
    };
    assert!(Kernel::start(&spec, dir.path(), &|| false, |_| {}).is_err());
}
