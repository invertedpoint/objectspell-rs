//! What a component's own parts hold to reach the rest of its topology.

use std::cell::Cell;
use std::sync::{Arc, OnceLock};

use tokio::sync::mpsc::UnboundedReceiver;

use crate::moments::{Emitted, Handled, ListenerDied, Missing, StopAsked, Unrouted};
use crate::omicron::Trigger;
use crate::scheme::Scheme;
use crate::signal::Signal;

/// A component's handle on the library's internals. Opaque: pass it on.
///
/// The component's emitter and its listener keep one, and so does the task that empties its queue
/// if its listener dies. It is cheap to clone. Whoever still keeps one after `connect()` has
/// returned keeps the topology's queues in memory too, empty as they are.
#[derive(Clone)]
pub struct Link {
    scheme: Arc<Scheme>,
    component: usize,
}

// The five moments a component's own parts cause, and no other.
impl Link {
    /// The link of component number `component`.
    pub(crate) fn new(scheme: &Arc<Scheme>, component: usize) -> Self {
        Self {
            scheme: Arc::clone(scheme),
            component,
        }
    }

    /// The component emitted `signal`.
    pub(crate) fn emitted(&self, signal: Signal) {
        self.scheme.trigger(Emitted::new(self.component, signal));
    }

    /// `disconnect()` was called.
    pub(crate) fn stop_asked(&self) {
        self.scheme.trigger(StopAsked);
    }

    /// A signal taken from `queue` is done: the listener has finished it, or drain has dropped it
    /// from a dead listener's queue.
    pub(crate) fn handled(&self, queue: &UnboundedReceiver<Signal>) {
        let listener = self.component;
        self.scheme.trigger(Handled { listener, queue });
    }

    /// The listener had nothing to handle `signal` with.
    pub(crate) fn unrouted(&self, signal: &Signal, missing: Missing) {
        self.scheme.trigger(Unrouted { signal, missing });
    }

    /// The listener has died. It has closed `queue`, and `in_hand` says whether it had a signal
    /// that was not yet counted as handled.
    pub(crate) fn died(&self, queue: UnboundedReceiver<Signal>, in_hand: bool) {
        self.scheme.trigger(ListenerDied {
            listener: self.component,
            queue: Cell::new(Some(queue)),
            in_hand,
            link: self.clone(),
        });
    }

    /// The component's number.
    #[cfg(test)]
    pub(crate) fn component(&self) -> usize {
        self.component
    }
}

/// Where an emitter keeps its link. Cheap to clone; every clone is the same slot.
#[derive(Clone)]
pub struct LinkSlot(Arc<OnceLock<Link>>);

impl LinkSlot {
    /// An empty slot.
    pub(crate) fn new() -> Self {
        Self(Arc::new(OnceLock::new()))
    }

    /// Put `link` in the slot. A slot keeps the first link it is given: a later one is ignored.
    pub fn set(&self, link: Link) {
        let _ = self.0.set(link);
    }

    /// The link, once one has been set.
    pub(crate) fn get(&self) -> Option<&Link> {
        self.0.get()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Link, LinkSlot};
    use crate::scheme::Scheme;

    #[test]
    fn a_second_link_is_ignored() {
        let scheme = Arc::new(Scheme::new(2));
        let slot = LinkSlot::new();
        let clone = slot.clone();

        slot.set(Link::new(&scheme, 1));
        clone.set(Link::new(&scheme, 0));

        assert_eq!(slot.get().map(Link::component), Some(1));
    }
}
