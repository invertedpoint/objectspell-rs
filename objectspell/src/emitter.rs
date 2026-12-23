use crate::link::{Link, LinkSlot};
use crate::signal::Signal;

/// Core emitter infrastructure: a component's name, and the slot for its link.
///
/// The queues of the components that listen to it are not kept here. The link, which
/// [`connect`](crate::Connector::connect) hands out once the wiring has passed, takes each signal
/// to them.
pub struct EmitterCore {
    /// The name signals from this emitter travel under: the component's own name.
    pub channel_name: String,
    link: LinkSlot,
}

impl EmitterCore {
    /// Create an emitter that broadcasts under the given component name, with no link yet.
    pub fn new(channel_name: impl Into<String>) -> Self {
        Self {
            channel_name: channel_name.into(),
            link: LinkSlot::new(),
        }
    }

    /// The slot this emitter keeps its link in. A component written by hand sets it in
    /// [`AnyState::take_link`](crate::AnyState::take_link).
    pub fn link_slot(&self) -> LinkSlot {
        self.link.clone()
    }

    /// The link, once one has been set.
    pub(crate) fn link(&self) -> Option<&Link> {
        self.link.get()
    }

    /// Broadcast a signal to every component that listens to this emitter.
    ///
    /// Without a link, which means before the topology is wired, this does nothing, and so does an
    /// emitter nobody listens to. Once the topology is closed nothing is sent and a line goes to
    /// stderr, unless this is the Connector's emitter.
    pub fn broadcast(&self, signal: Signal) {
        if let Some(link) = self.link() {
            link.emitted(signal);
        }
    }
}
