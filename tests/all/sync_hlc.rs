use std::cmp::Ordering;
use std::str::FromStr;

use rs_tickets::sync::{EntityUid, Hlc, HlcClock, OpId, ReplicaId, UlidGenerator, is_far_future};
use ulid::Ulid;

fn replica(value: u128) -> ReplicaId {
    ReplicaId::from_u128(value)
}

#[test]
fn tick_is_monotonic_and_survives_clock_rollback() {
    let mut clock = HlcClock::new(replica(1));

    let first = clock.tick(1_000);
    let second = clock.tick(1_000);
    let rolled_back = clock.tick(900);

    assert_eq!((first.wall_ms, first.counter), (1_000, 0));
    assert_eq!((second.wall_ms, second.counter), (1_000, 1));
    assert_eq!((rolled_back.wall_ms, rolled_back.counter), (1_000, 2));
    assert!(first < second && second < rolled_back);
}

#[test]
fn tick_after_observe_is_greater_than_remote() {
    let local = replica(1);
    let remote = Hlc {
        wall_ms: 2_000,
        counter: 7,
        replica: replica(9),
    };
    let mut clock = HlcClock::new(local);

    clock.observe(remote);
    let next = clock.tick(1_500);

    assert!(next > remote);
    assert_eq!((next.wall_ms, next.counter), (2_000, 8));
    assert_eq!(next.replica, local);
}

#[test]
fn text_order_matches_structural_order_and_round_trips() {
    let values = [
        Hlc {
            wall_ms: 9,
            counter: 99,
            replica: replica(2),
        },
        Hlc {
            wall_ms: 10,
            counter: 0,
            replica: replica(1),
        },
        Hlc {
            wall_ms: 10,
            counter: 0,
            replica: replica(2),
        },
        Hlc {
            wall_ms: 10,
            counter: 1,
            replica: replica(1),
        },
    ];

    for left in values {
        assert_eq!(Hlc::from_str(&left.to_string()).unwrap(), left);
        for right in values {
            assert_eq!(left.cmp(&right), left.to_string().cmp(&right.to_string()));
        }
    }

    assert_eq!(values[0].to_string().len(), 54);
}

#[test]
fn far_future_threshold_is_strictly_more_than_five_minutes() {
    let at_threshold = Hlc {
        wall_ms: 400_000,
        counter: 0,
        replica: replica(1),
    };
    let over_threshold = Hlc {
        wall_ms: 400_001,
        ..at_threshold
    };

    assert!(!is_far_future(&at_threshold, 100_000));
    assert!(is_far_future(&over_threshold, 100_000));
    assert!(!is_far_future(&at_threshold, 500_000));
    assert_eq!(at_threshold.cmp(&over_threshold), Ordering::Less);
}

#[test]
fn id_generation_can_be_injected() {
    struct SequentialGenerator(u128);

    impl UlidGenerator for SequentialGenerator {
        fn next_ulid(&mut self) -> Ulid {
            let next = Ulid::from(self.0);
            self.0 += 1;
            next
        }
    }

    let mut generator = SequentialGenerator(40);
    assert_eq!(ReplicaId::generate(&mut generator), ReplicaId::from_u128(40));
    assert_eq!(OpId::generate(&mut generator), OpId::from_u128(41));
    assert_eq!(EntityUid::generate(&mut generator), EntityUid::from_u128(42));
}
