use std::collections::{BTreeMap, BTreeSet};

use crate::listener::ListenerHandle;
use crate::signal::Signal;
use crate::topology::Topology;

/// What the library needs to know about a component. Fixed once the component is made.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Facts {
    /// The component's name, which is the channel its signals travel on.
    pub name: String,
    /// The signals it sends.
    pub routes: Vec<&'static str>,
    /// The channels it listens to: everything its receivers take, the built-in Connector receiver and
    /// any generic ones included. Wiring goes by this. A listening component without `Connector` here
    /// never hears `disconnected`, and `connect()` waits for it forever.
    pub channels: BTreeSet<String>,
    /// What was written for it: channel to routes. Only this is checked.
    pub declared: BTreeMap<String, BTreeSet<String>>,
}

impl Facts {
    /// Facts for a component of this name: it sends nothing and listens to nothing yet.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            routes: Vec::new(),
            channels: BTreeSet::new(),
            declared: BTreeMap::new(),
        }
    }
}

/// Trait to allow abstracting over typed States in the Connector.
/// `#[objectspell::state]` implements this on a generated wrapper around `Arc<Mutex<T>>`.
#[async_trait::async_trait]
pub trait AnyState: Send + Sync {
    /// Start the signal listening loop, counting what it handles in `topology`.
    ///
    /// Start it through [`StateCore::spawn_listener`](crate::StateCore::spawn_listener): it is
    /// the only listener that counts, and the Connector never sees silence for a signal that
    /// nothing counts as handled.
    ///
    /// `None` for a state that listens to nothing.
    async fn start_listener(&self, topology: &Topology) -> Option<ListenerHandle>;

    /// The sender half of the state's channel. Used by emitters to broadcast signals here.
    ///
    /// Every signal queued to it must come through a counted broadcast. A signal pushed through
    /// this sender directly is counted as handled but never as sent, so the counts no longer
    /// match: the topology can end early, or never end.
    async fn sender(&self) -> Option<tokio::sync::mpsc::UnboundedSender<Signal>>;

    /// What the library needs to know about this component. Fixed once the component is made.
    fn facts(&self) -> &Facts;

    /// Broadcast a signal from this state's emitter to all connected receivers.
    async fn broadcast(&self, signal: Signal);

    /// Connect a receiver (another state's sender) to this state's emitter, within `topology`.
    ///
    /// The first receiver gives the emitter its count in the topology.
    async fn connect_receiver(
        &self,
        sender: tokio::sync::mpsc::UnboundedSender<Signal>,
        topology: &Topology,
    );
}
