use std::time::Duration;

use wasmtime::ResourceLimiter;

use super::{Budget, EPOCH_TICK, Exceeded, Limiter, Limits};

#[test]
fn deadlines_round_up_to_ticks_with_a_spare_one() {
    let budget = |deadline| Budget {
        deadline,
        fuel: None,
    };
    assert_eq!(budget(Duration::ZERO).ticks(), 2);
    assert_eq!(budget(EPOCH_TICK).ticks(), 2);
    assert_eq!(budget(EPOCH_TICK + Duration::from_nanos(1)).ticks(), 3);
    assert_eq!(Budget::DEFAULT.ticks(), 201);
    assert_eq!(Budget::INTERACTIVE.ticks(), 11);
    assert_eq!(budget(Duration::MAX).ticks(), u64::MAX);
}

#[test]
fn no_fuel_limit_means_all_the_fuel() {
    assert_eq!(Budget::DEFAULT.fuel(), u64::MAX);
    let budget = Budget {
        fuel: Some(7),
        ..Budget::DEFAULT
    };
    assert_eq!(budget.fuel(), 7);
}

#[test]
fn the_limiter_tracks_totals_across_memories() {
    let mut limiter = Limiter::new(&Limits {
        memory_bytes: 100,
        table_elements: 10,
        ..Limits::default()
    });
    assert!(limiter.memory_growing(0, 60, None).expect("first"));
    assert!(limiter.memory_growing(0, 30, None).expect("second"));
    assert!(limiter.memory_growing(30, 40, None).expect("grow"));
    assert!(limiter.memory_growing(60, 61, None).is_err());
    assert_eq!(limiter.exceeded.take(), Some(Exceeded::Memory));

    assert!(limiter.table_growing(0, 10, None).expect("table"));
    assert!(limiter.table_growing(10, 11, None).is_err());
    assert_eq!(limiter.exceeded, Some(Exceeded::Tables));
}
