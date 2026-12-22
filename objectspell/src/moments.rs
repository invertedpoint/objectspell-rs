//! The moments the engine's points pass each other.

use tokio::sync::mpsc::UnboundedReceiver;

use crate::signal::Signal;

/// The Connector is always the first component.
pub(crate) const CONNECTOR: usize = 0;

/// A component is about to queue `copies` copies of a signal.
pub(crate) struct Sending {
    /// The emitting component.
    pub(crate) from: usize,
    /// How many copies go out.
    pub(crate) copies: u64,
}

/// A copy counted by `Sending` could not be queued.
pub(crate) struct NotSent {
    /// The emitting component.
    pub(crate) from: usize,
}

/// A listener has finished a signal: its handlers returned, or it reported the signal unrouted.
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
