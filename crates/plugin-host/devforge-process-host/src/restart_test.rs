use std::time::{Duration, Instant};

use super::{CrashHistory, RestartDecision, RestartPolicy};

fn secs(n: u64) -> Duration {
    Duration::from_secs(n)
}

fn delay(decision: RestartDecision) -> Duration {
    match decision {
        RestartDecision::Restart { delay, .. } => delay,
        RestartDecision::GiveUp { crashes } => panic!("gave up after {crashes}"),
    }
}

#[test]
fn backs_off_exponentially_up_to_the_cap() {
    let mut history = CrashHistory::new(RestartPolicy {
        max_crashes: 100,
        window: secs(3600),
        ..RestartPolicy::default()
    });
    let start = Instant::now();
    let delays: Vec<_> = (0..9)
        .map(|n| delay(history.record(start + secs(n))))
        .collect();
    assert_eq!(delays, [1, 2, 4, 8, 16, 32, 60, 60, 60].map(secs).to_vec());
    assert_eq!(history.recent(), 9);
}

#[test]
fn gives_up_after_too_many_crashes_in_the_window() {
    let mut history = CrashHistory::new(RestartPolicy::default());
    let start = Instant::now();
    for n in 1..=4 {
        assert_eq!(
            history.record(start + secs(u64::from(n))),
            RestartDecision::Restart {
                attempt: n,
                delay: secs(1 << (n - 1)),
            }
        );
    }
    assert_eq!(
        history.record(start + secs(10)),
        RestartDecision::GiveUp { crashes: 5 }
    );
}

#[test]
fn old_crashes_leave_the_window() {
    let mut history = CrashHistory::new(RestartPolicy::default());
    let start = Instant::now();
    for n in 0..4 {
        history.record(start + secs(n));
    }
    // Five minutes after the first crash it no longer counts.
    assert_eq!(
        history.record(start + secs(300)),
        RestartDecision::Restart {
            attempt: 4,
            delay: secs(8)
        }
    );
    // Long after all of them, the plugin starts over at the initial delay.
    assert_eq!(
        history.record(start + secs(1000)),
        RestartDecision::Restart {
            attempt: 1,
            delay: secs(1)
        }
    );
    history.reset();
    assert_eq!(history.recent(), 0);
}

#[test]
fn a_budget_of_one_never_restarts() {
    let mut history = CrashHistory::new(RestartPolicy {
        max_crashes: 1,
        ..RestartPolicy::default()
    });
    assert_eq!(
        history.record(Instant::now()),
        RestartDecision::GiveUp { crashes: 1 }
    );
}
