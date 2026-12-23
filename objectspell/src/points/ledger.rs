//! The ledger: counts the signals sent and handled, and announces silence once the topology is
//! stopping.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::moments::{Handled, ListenerDied, NotSent, Quiet, Sending, Stopping};
use crate::omicron::{On, Trigger};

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

/// Counts every signal sent and handled, per component, and triggers `Quiet` when the topology
/// is stopping and the two totals are equal.
///
/// Why all of it is `SeqCst`: two threads can look at the same time. `Handled` adds to a count and
/// then reads `stopping`; `Stopping` sets `stopping` and then reads the counts. Think of two people
/// who each leave a note and then look for the other's. With `SeqCst` at least one of them finds
/// the other's note. With any weaker ordering both may look too early, each takes the other to be
/// still busy, nobody finds silence, and the topology never closes. Every check reads only after
/// its own write.
pub(crate) struct Ledger {
    sent: Vec<Count>,
    handled: Vec<Count>,
    stopping: AtomicBool,
}

impl Ledger {
    /// A ledger for `components` components, all counts at zero.
    pub(crate) fn new(components: usize) -> Self {
        Self {
            sent: (0..components).map(|_| Count::new()).collect(),
            handled: (0..components).map(|_| Count::new()).collect(),
            stopping: AtomicBool::new(false),
        }
    }

    /// The totals, sent and handled.
    #[cfg(test)]
    pub(crate) fn totals(&self) -> (u64, u64) {
        let handled = self.handled.iter().map(Count::get).sum();
        let sent = self.sent.iter().map(Count::get).sum();
        (sent, handled)
    }

    /// Trigger `Quiet` if every signal sent has been handled.
    ///
    /// Reads every handled count first and every sent count after. A handler's emits are counted
    /// before its own signal is, so the totals are equal only when nothing is queued and no
    /// handler runs, and a signal sent between the two reads can only make them differ. Read the
    /// other way round, a handler could emit and finish between the two reads, and the ledger
    /// would see silence while work was still queued.
    fn look<S: Trigger<Quiet>>(&self, scheme: &S) {
        let handled: u64 = self.handled.iter().map(Count::get).sum();
        let sent: u64 = self.sent.iter().map(Count::get).sum();
        if handled == sent {
            scheme.trigger(Quiet);
        }
    }
}

impl<S> On<Sending, S> for Ledger {
    fn on(&self, moment: &Sending, _scheme: &S) {
        self.sent[moment.from].add(moment.copies);
    }
}

impl<S: Trigger<Quiet>> On<NotSent, S> for Ledger {
    fn on(&self, moment: &NotSent, scheme: &S) {
        self.sent[moment.from].take_back();
        if self.stopping.load(Ordering::SeqCst) {
            self.look(scheme);
        }
    }
}

impl<S: Trigger<Quiet>> On<Handled<'_>, S> for Ledger {
    fn on(&self, moment: &Handled<'_>, scheme: &S) {
        self.handled[moment.listener].add(1);
        if self.stopping.load(Ordering::SeqCst) && moment.queue.is_empty() {
            self.look(scheme);
        }
    }
}

impl<S: Trigger<Quiet>> On<ListenerDied, S> for Ledger {
    fn on(&self, moment: &ListenerDied, scheme: &S) {
        // Nobody else will count the signal the listener had taken from its queue.
        if moment.in_hand {
            self.handled[moment.listener].add(1);
        }
        if self.stopping.load(Ordering::SeqCst) {
            self.look(scheme);
        }
    }
}

impl<S: Trigger<Quiet>> On<Stopping, S> for Ledger {
    fn on(&self, _moment: &Stopping, scheme: &S) {
        self.stopping.store(true, Ordering::SeqCst);
        self.look(scheme);
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::sync::Arc;

    use tokio::sync::mpsc::unbounded_channel;

    use super::Ledger;
    use crate::link::Link;
    use crate::moments::{Handled, ListenerDied, NotSent, Sending, Stopping};
    use crate::omicron::On;
    use crate::points::Recorder;
    use crate::scheme::Scheme;
    use crate::signal::Signal;

    fn sending(ledger: &Ledger, scheme: &Recorder, copies: u64) {
        ledger.on(&Sending { from: 0, copies }, scheme);
    }

    fn handled(ledger: &Ledger, scheme: &Recorder, listener: usize) {
        let (_sender, queue) = unbounded_channel::<Signal>();
        ledger.on(
            &Handled {
                listener,
                queue: &queue,
            },
            scheme,
        );
    }

    #[test]
    fn a_topology_is_quiet_only_when_everything_sent_is_handled() {
        let (ledger, scheme) = (Ledger::new(2), Recorder::default());
        sending(&ledger, &scheme, 2);
        ledger.on(&Stopping, &scheme);
        handled(&ledger, &scheme, 1);
        assert!(scheme.taken().is_empty());
        handled(&ledger, &scheme, 1);
        assert_eq!(scheme.taken(), ["quiet"]);
        assert_eq!(ledger.totals(), (2, 2));
    }

    #[test]
    fn silence_is_announced_only_once_stopping() {
        let (ledger, scheme) = (Ledger::new(2), Recorder::default());
        sending(&ledger, &scheme, 1);
        handled(&ledger, &scheme, 1);
        assert!(scheme.taken().is_empty());
        ledger.on(&Stopping, &scheme);
        assert_eq!(scheme.taken(), ["quiet"]);
    }

    #[test]
    fn a_count_taken_back_is_not_counted() {
        let (ledger, scheme) = (Ledger::new(2), Recorder::default());
        sending(&ledger, &scheme, 1);
        ledger.on(&Stopping, &scheme);
        assert!(scheme.taken().is_empty());
        ledger.on(&NotSent { from: 0 }, &scheme);
        assert_eq!(scheme.taken(), ["quiet"]);
        assert_eq!(ledger.totals(), (0, 0));
    }

    #[test]
    fn a_failed_send_takes_its_count_back_and_the_live_copy_still_counts() {
        let (ledger, scheme) = (Ledger::new(2), Recorder::default());
        sending(&ledger, &scheme, 2);
        ledger.on(&Stopping, &scheme);
        ledger.on(&NotSent { from: 0 }, &scheme);
        assert!(scheme.taken().is_empty());
        handled(&ledger, &scheme, 1);
        assert_eq!(scheme.taken(), ["quiet"]);
    }

    #[test]
    fn a_listener_that_dies_last_leaves_silence() {
        let (ledger, scheme) = (Ledger::new(2), Recorder::default());
        sending(&ledger, &scheme, 1);
        ledger.on(&Stopping, &scheme);
        assert!(scheme.taken().is_empty());

        let link = Link::new(&Arc::new(Scheme::new(2)), 1);
        ledger.on(
            &ListenerDied {
                listener: 1,
                queue: Cell::new(None),
                in_hand: true,
                link,
            },
            &scheme,
        );
        assert_eq!(scheme.taken(), ["quiet"]);
    }
}
