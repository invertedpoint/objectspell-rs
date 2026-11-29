use std::collections::{BTreeSet, HashMap};

use crate::listener::ListenerHandle;
use crate::signal::Signal;
use crate::topology::Topology;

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

    /// The channels this state is listening to.
    async fn channels(&self) -> Vec<String>;

    /// The name of the channel this state's emitter broadcasts as.
    async fn emitter_name(&self) -> String;

    /// The routes this component declares it sends.
    async fn emitter_routes(&self) -> Vec<&'static str>;

    /// The receivers this component declares, as the user wrote them: channel to routes.
    async fn declared_routes(&self) -> HashMap<String, BTreeSet<String>>;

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
