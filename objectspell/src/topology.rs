//! How the Connector tells that a topology has fallen silent.
//!
//! Every emitter counts the copies of a signal it queues, and every listener counts the signals
//! it has finished. A topology is *silent* when the two totals are equal, which can only be so
//! when nothing is queued and no handler runs: a handler's own emits are counted before the
//! signal that caused them is.

use std::future::{poll_fn, Future};
use std::pin::pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::Poll;

use tokio::sync::mpsc::UnboundedReceiver;
use tokio::sync::Notify;

use crate::signal::Signal;

/// One component's count of signals, alone on a cache line so that components counting at the
/// same time do not contend. 128 bytes covers the adjacent-line prefetch of x86 and the line
/// size of Apple silicon.
#[repr(align(128))]
pub(crate) struct Count(AtomicU64);

impl Count {
    fn new() -> Self {
        Self(AtomicU64::new(0))
    }

    /// Count `n` more.
    pub(crate) fn add(&self, n: u64) {
        self.0.fetch_add(n, Ordering::SeqCst);
    }

    /// Un-count one: a signal that was counted but never queued.
    pub(crate) fn take_back(&self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }

    fn get(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The two flags, on a line of their own. They change once per run, and every signal reads them.
#[repr(align(128))]
struct Flags {
    stopping: AtomicBool,
    closed: AtomicBool,
}

/// The counts of every component, kept only so that they can be read together.
#[derive(Default)]
struct Counts {
    sent: Vec<Arc<Count>>,
    handled: Vec<Arc<Count>>,
}

/// A queue whose component has died, and the count of the signals that component handled.
type Dead = (UnboundedReceiver<Signal>, Arc<Count>);

struct Inner {
    flags: Flags,
    notify: Notify,
    /// Taken while wiring and while checking for silence, never on the signal path.
    counts: Mutex<Counts>,
    /// Taken by a dying listener's guard (once per panic) and by `changed()`.
    dead: Mutex<Vec<Dead>>,
}

/// What every component wired by one `connect()` shares, so that the Connector can tell when the
/// topology has fallen silent.
///
/// A topology is *active* while a signal is queued or a handler runs, and *silent* while it
/// waits for something outside itself. `Connector::disconnect` announces the end. Once the
/// topology is silent, `connect()` emits `disconnected`, and returns after that signal's
/// handlers. `connect()` creates one and gives a clone to each emitter and listener it wires. An
/// [`AnyState`](crate::AnyState) implementation holds it, and a test can make one.
#[derive(Clone)]
pub struct Topology(Arc<Inner>);

impl Topology {
    /// A topology with no components, not stopping, not closed.
    pub fn new() -> Self {
        Self(Arc::new(Inner {
            flags: Flags {
                stopping: AtomicBool::new(false),
                closed: AtomicBool::new(false),
            },
            notify: Notify::new(),
            counts: Mutex::new(Counts::default()),
            dead: Mutex::new(Vec::new()),
        }))
    }

    /// A new count for one emitter's sent signals.
    pub(crate) fn emitter(&self) -> Arc<Count> {
        let count = Arc::new(Count::new());
        self.counts().sent.push(Arc::clone(&count));
        count
    }

    /// A new count for one listener's handled signals.
    pub(crate) fn listener(&self) -> Arc<Count> {
        let count = Arc::new(Count::new());
        self.counts().handled.push(Arc::clone(&count));
        count
    }

    fn counts(&self) -> std::sync::MutexGuard<'_, Counts> {
        self.0.counts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Mark the topology as stopping. True the first time, false after that.
    pub(crate) fn stop(&self) -> bool {
        !self.0.flags.stopping.swap(true, Ordering::SeqCst)
    }

    /// Has `disconnect()` been called?
    pub(crate) fn is_stopping(&self) -> bool {
        self.0.flags.stopping.load(Ordering::SeqCst)
    }

    /// Close the topology: from now on every emitter but the Connector's refuses to send.
    pub(crate) fn close(&self) {
        self.0.flags.closed.store(true, Ordering::SeqCst);
    }

    /// Has the topology been closed?
    pub(crate) fn is_closed(&self) -> bool {
        self.0.flags.closed.load(Ordering::SeqCst)
    }

    /// Poke `connect()` to check again. A poke with nobody waiting is kept for the next wait.
    pub(crate) fn wake(&self) {
        self.0.notify.notify_one();
    }

    /// Is nothing queued and no handler running?
    ///
    /// Reads every handled count first and every sent count after. A handler's emits are
    /// counted before its own signal is, so the totals are equal only when nothing is queued
    /// and no handler runs, and a signal sent between the two reads can only make them differ.
    pub(crate) fn is_quiet(&self) -> bool {
        let counts = self.counts();
        let handled: u64 = counts.handled.iter().map(|count| count.get()).sum();
        let sent: u64 = counts.sent.iter().map(|count| count.get()).sum();
        handled == sent
    }

    /// Take over the queue of a listener that has died, with that listener's count.
    ///
    /// The queue must already be closed. From now on `changed()` receives what is left in it,
    /// and whatever a late send still pushes, counting each signal as handled, until tokio says
    /// the queue is closed and nothing is on its way.
    pub(crate) fn hand_over(&self, queue: UnboundedReceiver<Signal>, handled: Arc<Count>) {
        let mut dead = self.0.dead.lock().unwrap_or_else(PoisonError::into_inner);
        dead.push((queue, handled));
        drop(dead);
        self.wake();
    }

    /// Resolves on a poke, or once a handed-over queue has given up a signal.
    ///
    /// Polling a queue makes the caller its waker, so tokio wakes this when a send that was
    /// past its closed check lands in a queue that looked empty.
    pub(crate) async fn changed(&self) {
        let mut notified = pin!(self.0.notify.notified());

        poll_fn(|cx| {
            // User values, dropped once the lock is released.
            let mut taken = Vec::new();

            let mut dead = self.0.dead.lock().unwrap_or_else(PoisonError::into_inner);
            dead.retain_mut(|(queue, handled)| loop {
                match queue.poll_recv(cx) {
                    Poll::Ready(Some(signal)) => {
                        handled.add(1);
                        taken.push(signal);
                    }
                    // Closed, and nothing on its way: finished, and polling it again would spin.
                    Poll::Ready(None) => break false,
                    Poll::Pending => break true,
                }
            });
            drop(dead);

            if taken.is_empty() {
                notified.as_mut().poll(cx)
            } else {
                Poll::Ready(())
            }
        })
        .await
    }
}

impl Default for Topology {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::sync::mpsc;

    use super::*;

    #[test]
    fn a_topology_is_quiet_only_when_everything_sent_is_handled() {
        let topology = Topology::new();
        let sent = topology.emitter();
        let handled = topology.listener();

        sent.add(2);
        handled.add(1);
        assert!(!topology.is_quiet(), "2 sent, 1 handled");

        handled.add(1);
        assert!(topology.is_quiet(), "2 sent, 2 handled");
    }

    #[test]
    fn a_count_taken_back_is_not_counted() {
        let topology = Topology::new();
        let sent = topology.emitter();

        sent.add(1);
        assert!(!topology.is_quiet());

        sent.take_back();
        assert!(topology.is_quiet());
    }

    #[test]
    fn stopping_happens_once() {
        let topology = Topology::new();

        assert!(!topology.is_stopping());
        assert!(topology.stop());
        assert!(!topology.stop());
        assert!(topology.is_stopping());
    }

    #[test]
    fn closing_is_seen_by_every_clone() {
        let topology = Topology::new();
        let other = topology.clone();

        assert!(!other.is_closed());
        topology.close();
        assert!(other.is_closed());
    }

    /// A listener died with signals still in its queue. They were counted when they were sent,
    /// and nobody will handle them, so `changed()` takes them and counts them as handled.
    #[tokio::test]
    async fn signals_left_in_a_dead_queue_do_not_keep_the_topology_active() {
        let topology = Topology::new();
        let sent = topology.emitter();
        let handled = topology.listener();

        let (tx, mut queue) = mpsc::unbounded_channel();
        sent.add(2);
        tx.send(Signal::new("Gone", "first")).unwrap();
        tx.send(Signal::new("Gone", "second")).unwrap();
        queue.close();

        topology.stop();
        topology.hand_over(queue, handled);
        assert!(!topology.is_quiet(), "nothing has taken the signals yet");

        // Every wait is bounded: the failure to be shown is an assertion, not a hang.
        tokio::time::timeout(Duration::from_secs(5), async {
            while !(topology.is_stopping() && topology.is_quiet()) {
                topology.changed().await;
            }
        })
        .await
        .expect("the topology fell silent once changed() had taken the signals");

        assert!(topology.is_quiet());
    }

    /// A send that was past tokio's closed check when the listener died lands after the
    /// hand-over. Polling the queue made `changed()` its waker, so the late signal wakes it and
    /// is counted as handled.
    #[tokio::test]
    async fn a_signal_that_lands_in_a_handed_over_queue_wakes_changed() {
        let topology = Topology::new();
        let sent = topology.emitter();
        let handled = topology.listener();

        // Left open: it stands in for a closed queue whose last send is still under way.
        let (tx, queue) = mpsc::unbounded_channel();
        topology.hand_over(queue, handled);
        topology.changed().await; // the hand-over's own poke

        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(20)).await;
            sent.add(1);
            let _ = tx.send(Signal::new("Gone", "late"));
        });

        // The sleep is polled first, so only the queue's waker can resolve this in time.
        tokio::select! {
            biased;
            () = tokio::time::sleep(Duration::from_secs(5)) => {
                panic!("the late signal did not wake changed()")
            }
            () = topology.changed() => {}
        }
        assert!(topology.is_quiet(), "changed() counted the late signal");
    }
}
