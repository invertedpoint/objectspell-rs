use std::collections::{BTreeMap, BTreeSet};

use tokio::sync::mpsc::UnboundedSender;

use crate::link::Link;
use crate::listener::ListenerHandle;
use crate::signal::Signal;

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
pub trait AnyState: Send + Sync {
    /// What the library needs to know about this component.
    fn facts(&self) -> &Facts;

    /// The sending half of its queue, if it has one. Every signal must come through an emitter: one
    /// pushed in directly is counted as handled but never as sent, so the topology can end early, or
    /// never.
    fn queue(&self) -> Option<UnboundedSender<Signal>>;

    /// Give its emitter the link, with [`LinkSlot::set`](crate::LinkSlot::set). A component that
    /// sends nothing ignores it.
    ///
    /// By the time this is called, `connected` is in every queue, so whatever the component emits
    /// from then on comes after it. An emitter keeps the first link it is given, so it stays with
    /// the first topology it is connected in.
    fn take_link(&self, link: Link);

    /// Start its listener with [`StateCore::spawn_listener`](crate::StateCore::spawn_listener), the
    /// only one that counts. `None` for a component that listens to nothing.
    fn start_listener(&self, link: Link) -> Option<ListenerHandle>;
}
