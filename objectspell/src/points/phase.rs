//! Phase: running, then stopping, then closed, each change made once.

use std::sync::atomic::{AtomicU8, Ordering};

use tokio::sync::Notify;

use crate::moments::{Closed, Quiet, StopAsked, Stopping};
use crate::omicron::{On, Trigger};

const RUNNING: u8 = 0;
const STOPPING: u8 = 1;
const CLOSED: u8 = 2;

/// Moves the topology from running to stopping to closed. Each change is one `compare_exchange`
/// made before the moment is triggered, so a `Quiet` that arrives inside `Closed`'s own list, or
/// two at once, finds the change made and does nothing more.
pub(crate) struct Phase {
    state: AtomicU8,
    closing: Notify,
}

impl Phase {
    /// A topology that is running.
    pub(crate) fn new() -> Self {
        Self {
            state: AtomicU8::new(RUNNING),
            closing: Notify::new(),
        }
    }

    /// Resolves once the topology has closed. Only `connect()` calls it, once.
    pub(crate) async fn closed(&self) {
        self.closing.notified().await;
    }

    /// Has the topology closed?
    #[cfg(test)]
    pub(crate) fn is_closed(&self) -> bool {
        self.state.load(Ordering::SeqCst) == CLOSED
    }

    fn change(&self, from: u8, to: u8) -> bool {
        self.state
            .compare_exchange(from, to, Ordering::SeqCst, Ordering::SeqCst)
            .is_ok()
    }
}

impl<S: Trigger<Stopping>> On<StopAsked, S> for Phase {
    fn on(&self, _moment: &StopAsked, scheme: &S) {
        if self.change(RUNNING, STOPPING) {
            scheme.trigger(Stopping);
        }
    }
}

impl<S: Trigger<Closed>> On<Quiet, S> for Phase {
    fn on(&self, _moment: &Quiet, scheme: &S) {
        if self.change(STOPPING, CLOSED) {
            scheme.trigger(Closed);
            // Keeps the poke if `closed()` is not waiting yet.
            self.closing.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    use tokio::time::timeout;

    use super::Phase;
    use crate::moments::{Closed, Quiet, StopAsked, Stopping};
    use crate::omicron::{On, Trigger};
    use crate::points::Recorder;

    #[test]
    fn stopping_happens_once() {
        let (phase, scheme) = (Phase::new(), Recorder::default());
        phase.on(&StopAsked, &scheme);
        phase.on(&StopAsked, &scheme);
        assert_eq!(scheme.taken(), ["stopping"]);
    }

    #[test]
    fn silence_closes_a_stopping_topology_once() {
        let (phase, scheme) = (Phase::new(), Recorder::default());
        phase.on(&Quiet, &scheme);
        assert!(scheme.taken().is_empty());
        phase.on(&StopAsked, &scheme);
        phase.on(&Quiet, &scheme);
        phase.on(&Quiet, &scheme);
        assert_eq!(scheme.taken(), ["stopping", "closed"]);
        assert!(phase.is_closed());
    }

    struct Looping {
        phase: Phase,
        closed: Cell<u32>,
    }
    impl Trigger<Stopping> for Looping {
        fn trigger(&self, _moment: Stopping) {}
    }
    impl Trigger<Closed> for Looping {
        fn trigger(&self, _moment: Closed) {
            self.closed.set(self.closed.get() + 1);
            self.phase.on(&Quiet, self);
        }
    }

    #[test]
    fn a_quiet_inside_closeds_list_does_nothing() {
        let scheme = Looping {
            phase: Phase::new(),
            closed: Cell::new(0),
        };
        scheme.phase.on(&StopAsked, &scheme);
        scheme.phase.on(&Quiet, &scheme);
        assert_eq!(scheme.closed.get(), 1);
    }

    struct Counting(AtomicUsize);
    impl Trigger<Stopping> for Counting {
        fn trigger(&self, _moment: Stopping) {}
    }
    impl Trigger<Closed> for Counting {
        fn trigger(&self, _moment: Closed) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn two_quiets_at_once_close_once() {
        for _ in 0..200 {
            let (phase, scheme) = (Phase::new(), Counting(AtomicUsize::new(0)));
            phase.on(&StopAsked, &scheme);
            // A spin start: `Barrier` releases its threads unevenly, and the first would finish
            // before the second woke.
            let ready = AtomicUsize::new(0);
            std::thread::scope(|scope| {
                for _ in 0..2 {
                    scope.spawn(|| {
                        ready.fetch_add(1, Ordering::SeqCst);
                        while ready.load(Ordering::SeqCst) < 2 {
                            std::hint::spin_loop();
                        }
                        phase.on(&Quiet, &scheme);
                    });
                }
            });
            assert_eq!(scheme.0.load(Ordering::SeqCst), 1);
        }
    }

    #[tokio::test]
    async fn closed_resolves_once_the_topology_has_closed() {
        let (phase, scheme) = (Phase::new(), Recorder::default());
        // A wait of no time still looks once.
        assert!(timeout(Duration::ZERO, phase.closed()).await.is_err());
        phase.on(&StopAsked, &scheme);
        assert!(timeout(Duration::ZERO, phase.closed()).await.is_err());
        phase.on(&Quiet, &scheme);
        assert!(timeout(Duration::from_secs(5), phase.closed())
            .await
            .is_ok());
    }
}
