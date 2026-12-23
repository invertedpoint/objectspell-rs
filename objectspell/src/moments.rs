//! The moments the engine's points pass each other.

use std::cell::Cell;

use tokio::sync::mpsc::UnboundedReceiver;

use crate::any_state::AnyState;
use crate::link::Link;
use crate::signal::Signal;

/// The Connector is always the first component.
pub(crate) const CONNECTOR: usize = 0;

/// The components of a topology have been gathered, and nothing has been wired or started.
pub(crate) struct Collected<'a> {
    /// The components, the Connector first.
    pub(crate) components: &'a [&'a dyn AnyState],
}

/// The wiring has been checked and found clean: the topology is to start.
pub(crate) struct Accepted<'a> {
    /// The components, the Connector first.
    pub(crate) components: &'a [&'a dyn AnyState],
    /// Each component's link, in the same order.
    pub(crate) links: Vec<Link>,
}

/// A component is about to queue `copies` copies of a signal.
pub(crate) struct Sending {
    /// The emitting component.
    pub(crate) from: usize,
    /// How many copies go out, counting the signal itself, which the last listener gets.
    pub(crate) copies: u64,
}

/// A copy counted by `Sending` could not be queued.
pub(crate) struct NotSent {
    /// The emitting component.
    pub(crate) from: usize,
}

/// A listener has finished a signal: its handlers returned, or it reported the signal unrouted.
/// Drain's task triggers it too, once for each signal left in a dead listener's queue.
pub(crate) struct Handled<'a> {
    /// The component that listens.
    pub(crate) listener: usize,
    /// Its queue, which may hold more signals.
    pub(crate) queue: &'a UnboundedReceiver<Signal>,
}

/// `disconnect()` was called.
pub(crate) struct StopAsked;

/// The topology has begun to stop. Triggered once.
pub(crate) struct Stopping;

/// Everything sent has been handled, and the topology is stopping.
pub(crate) struct Quiet;

/// The topology has closed. Triggered once.
pub(crate) struct Closed;

/// A component emitted a signal.
pub(crate) struct Emitted {
    /// The emitting component.
    pub(crate) from: usize,
    /// The signal, handed over in a cell because a reaction is only lent the moment. Delivery takes
    /// it, once.
    pub(crate) signal: Cell<Option<Signal>>,
}

impl Emitted {
    /// Component `from` emitted `signal`.
    pub(crate) fn new(from: usize, signal: Signal) -> Self {
        Self {
            from,
            signal: Cell::new(Some(signal)),
        }
    }
}

/// One copy of a signal was queued, and the next is still to go out. After the last there is nothing
/// left to lend, so this is not triggered for it.
pub(crate) struct Sent<'a> {
    /// The signal whose copy was queued.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) signal: &'a Signal,
}

/// A signal was emitted after the topology closed, and was not delivered.
pub(crate) struct Refused<'a> {
    /// The refused signal.
    pub(crate) signal: &'a Signal,
}

/// What a listener lacked for a signal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Missing {
    /// No receiver listens to the signal's channel.
    Channel,
    /// A receiver listens to the channel but has no handler for the route.
    Route,
}

/// A signal that reached a listener with nothing to handle it.
pub(crate) struct Unrouted<'a> {
    /// The signal.
    pub(crate) signal: &'a Signal,
    /// What was missing.
    pub(crate) missing: Missing,
}

/// A listener is dying: its thread is unwinding, and it has closed its queue.
pub(crate) struct ListenerDied {
    /// The component that listened.
    pub(crate) listener: usize,
    /// Its queue, handed over in a cell because a reaction is only lent the moment. Drain takes
    /// it, once.
    pub(crate) queue: Cell<Option<UnboundedReceiver<Signal>>>,
    /// It had received a signal that was not yet counted as handled.
    pub(crate) in_hand: bool,
    /// The dead component's link, for the task that empties the queue.
    pub(crate) link: Link,
}
