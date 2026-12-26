use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use tokio::sync::mpsc;

use crate::link::Link;
use crate::listener::ListenerHandle;
use crate::moments::Missing;
use crate::receiver::SignalDispatcher;
use crate::signal::Signal;

/// Dispatchers indexed by the channel they listen to, then by the route they handle.
///
/// Indexing on both is what keeps `signal.route` a key rather than something each dispatcher
/// has to compare itself against.
pub type Dispatchers = HashMap<String, HashMap<String, Vec<Box<dyn SignalDispatcher>>>>;

/// The `connected` route of the built-in Connector receiver. Nothing to do by default.
///
/// This is not decoration. A State wired to the Connector receives *every* signal the Connector
/// sends, so without a handler here every State that listens to anything at all would report
/// `Connector.connected` as unhandled. The two names below are the channel and route declared
/// by the `Connector` emitter in `connector.rs`.
struct ConnectedByDefault;

#[async_trait::async_trait]
impl SignalDispatcher for ConnectedByDefault {
    fn channel(&self) -> &'static str {
        "Connector"
    }

    fn route(&self) -> &'static str {
        "connected"
    }

    async fn dispatch(&self, _signal: &Signal) {}
}

/// The `disconnecting` route of the built-in Connector receiver. Nothing to do by default.
///
/// `disconnecting` stops nothing: the State stays connected, so it handles what is queued and
/// what is emitted from now on. The handler exists for the same reason as the one above, so
/// that a State which writes no `disconnecting` does not report it as unhandled.
struct DisconnectingByDefault;

#[async_trait::async_trait]
impl SignalDispatcher for DisconnectingByDefault {
    fn channel(&self) -> &'static str {
        "Connector"
    }

    fn route(&self) -> &'static str {
        "disconnecting"
    }

    async fn dispatch(&self, _signal: &Signal) {}
}

/// The `disconnected` route of the built-in Connector receiver: stop this State's listener.
///
/// Every listening State is given one of these. `disconnected` is the last signal of a
/// topology and goes out once the topology is silent, so this one handler ends every listener.
struct StopListening {
    is_stopped: Arc<AtomicBool>,
}

#[async_trait::async_trait]
impl SignalDispatcher for StopListening {
    fn channel(&self) -> &'static str {
        "Connector"
    }

    fn route(&self) -> &'static str {
        "disconnected"
    }

    async fn dispatch(&self, _signal: &Signal) {
        self.is_stopped.store(true, Ordering::Relaxed);
    }
}

/// A listener's queue, and the link it reports through.
///
/// If the listener panics, the component dies as it always has, but the topology must not wait
/// for it. Dropped while panicking, this closes the queue and hands it over through the link,
/// saying whether a signal was in hand. What is left in it, and what a send that was already
/// under way still pushes, is then received and counted as handled, until tokio says the queue
/// is closed and nothing is on its way. A drain here would miss that last send, which can pass
/// tokio's closed check before the queue is closed and push only after it has been drained.
struct Queue {
    rx: Option<mpsc::UnboundedReceiver<Signal>>,
    link: Link,
    /// A signal has been received and not yet counted.
    in_hand: bool,
}

impl Queue {
    fn new(rx: mpsc::UnboundedReceiver<Signal>, link: Link) -> Self {
        Self {
            rx: Some(rx),
            link,
            in_hand: false,
        }
    }

    /// The next signal, which is now in hand until `finish()` counts it.
    async fn recv(&mut self) -> Option<Signal> {
        let signal = self.rx.as_mut()?.recv().await;
        self.in_hand = signal.is_some();
        signal
    }

    /// The signal in hand is done: count it.
    fn finish(&mut self) {
        self.in_hand = false;
        if let Some(rx) = &self.rx {
            self.link.handled(rx);
        }
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            return;
        }

        let Some(mut rx) = self.rx.take() else {
            return;
        };

        // Later sends fail and take their count back.
        rx.close();
        self.link.died(rx, self.in_hand);
    }
}

/// Core state infrastructure. Manages the signal channel and dispatch.
///
/// Each State has:
/// - A channel (unbounded mpsc) for receiving signals
/// - Its dispatchers, indexed by channel and route, for routing signals to handlers
/// - A stop flag, set by `disconnected`, the last signal of a topology
///
/// Once started, its listener reports through its [`Link`] every signal it has finished, so that
/// the topology can tell when nothing is queued and no handler runs.
pub struct StateCore {
    rx: Option<mpsc::UnboundedReceiver<Signal>>,
    tx: mpsc::UnboundedSender<Signal>,
    dispatchers: Dispatchers,
    is_stopped: Arc<AtomicBool>,
    connector_installed: bool,
}

impl StateCore {
    /// Create a core with an empty queue and no receivers.
    pub fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Self {
            rx: Some(rx),
            tx,
            dispatchers: Dispatchers::new(),
            is_stopped: Arc::new(AtomicBool::new(false)),
            connector_installed: false,
        }
    }

    /// Get a clone of the sender for wiring to emitters.
    pub fn sender(&self) -> mpsc::UnboundedSender<Signal> {
        self.tx.clone()
    }

    /// Register a signal dispatcher under its own channel and route.
    ///
    /// Several dispatchers may share one route: that is how a receiver written by hand and the
    /// built-in Connector receiver both run for the same signal, in registration order.
    pub fn register(&mut self, dispatcher: Box<dyn SignalDispatcher>) {
        let channel = dispatcher.channel().to_string();
        let route = dispatcher.route().to_string();

        self.dispatchers
            .entry(channel)
            .or_default()
            .entry(route)
            .or_default()
            .push(dispatcher);
    }

    /// What is registered so far: channel to routes.
    ///
    /// Read before [`install_connector_receiver`](StateCore::install_connector_receiver), it
    /// gives only what was written for the component. Read after, it also holds the built-in
    /// Connector receiver, so its keys are the channels the component listens to. It is empty
    /// once the listener has started, because the dispatchers move into the listener.
    pub fn registered(&self) -> BTreeMap<String, BTreeSet<String>> {
        self.dispatchers
            .iter()
            .map(|(channel, routes)| (channel.clone(), routes.keys().cloned().collect()))
            .collect()
    }

    /// Give this State the built-in Connector receiver: `connected` and `disconnecting` do
    /// nothing, and `disconnected` is how it is told to stop.
    ///
    /// Only a State that already listens to something gets one. A State with no receivers never
    /// starts a listener, so there is nothing to stop, and giving it one would make the
    /// Connector wire itself to a component that handles nothing else.
    pub fn install_connector_receiver(&mut self) {
        if self.connector_installed || self.dispatchers.is_empty() {
            return;
        }

        self.connector_installed = true;
        self.register(Box::new(ConnectedByDefault));
        self.register(Box::new(DisconnectingByDefault));
        self.register(Box::new(StopListening {
            is_stopped: Arc::clone(&self.is_stopped),
        }));
    }

    /// Start the listener loop, unless this State listens to nothing.
    ///
    /// The listener reports through `link` every signal it has finished, after the handlers have
    /// returned. Returns `None` for a State with no receivers. Such a State holds a sender to its
    /// own queue for as long as it is connected, so a listener started for it would never end and
    /// would keep the whole topology from shutting down.
    pub fn spawn_listener(&mut self, link: Link) -> Option<ListenerHandle> {
        if self.dispatchers.is_empty() {
            return None;
        }

        let rx = self.rx.take()?;
        let dispatchers = std::mem::take(&mut self.dispatchers);
        let is_stopped = Arc::clone(&self.is_stopped);

        Some(ListenerHandle::spawn(async move {
            Self::listen(rx, dispatchers, is_stopped, link).await;
        }))
    }

    /// Process signals until the State is stopped or its queue closes.
    ///
    /// The stop flag is read between signals, never during one: a handler that is already
    /// running always finishes, and everything queued ahead of `disconnected` is handled
    /// before the loop ends. Each signal runs every handler registered for it, in registration
    /// order, or is reported as unrouted. It is counted once those handlers have returned, so
    /// what they emit is counted first.
    ///
    /// The queue sits in a [`Queue`] guard, so that a handler which panics cannot keep the
    /// topology from falling silent.
    async fn listen(
        rx: mpsc::UnboundedReceiver<Signal>,
        dispatchers: Dispatchers,
        is_stopped: Arc<AtomicBool>,
        link: Link,
    ) {
        let mut queue = Queue::new(rx, link);

        while !is_stopped.load(Ordering::Relaxed) {
            let Some(signal) = queue.recv().await else {
                break;
            };

            match handlers(&dispatchers, &signal) {
                Ok(handlers) => {
                    for handler in handlers {
                        handler.dispatch(&signal).await;
                    }
                }
                Err(missing) => queue.link.unrouted(&signal, missing),
            }

            // Dropped before it is counted: counting may find silence and close the topology,
            // and a parameter's own `Drop` may emit.
            drop(signal);
            queue.finish();
        }
    }
}

/// The handlers registered for the signal, or what was missing.
fn handlers<'a>(
    dispatchers: &'a Dispatchers,
    signal: &Signal,
) -> Result<&'a [Box<dyn SignalDispatcher>], Missing> {
    let routes = dispatchers.get(&signal.channel).ok_or(Missing::Channel)?;
    let handlers = routes.get(&signal.route).ok_or(Missing::Route)?;
    Ok(handlers)
}

impl Default for StateCore {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moments::Sending;
    use crate::omicron::Trigger;
    use crate::scheme::Scheme;

    /// Stands in for a dispatcher the `receiver` macro would generate.
    struct Probe;

    #[async_trait::async_trait]
    impl SignalDispatcher for Probe {
        fn channel(&self) -> &'static str {
            "Pinger"
        }

        fn route(&self) -> &'static str {
            "ping"
        }

        async fn dispatch(&self, _signal: &Signal) {}
    }

    #[test]
    fn register_indexes_a_dispatcher_by_channel_and_route() {
        let mut core = StateCore::new();
        core.register(Box::new(Probe));

        assert_eq!(core.dispatchers["Pinger"]["ping"].len(), 1);
    }

    #[test]
    fn a_core_that_listens_to_nothing_is_given_no_connector() {
        let mut core = StateCore::new();
        core.install_connector_receiver();

        assert!(core.registered().is_empty());
        let link = Link::new(&Arc::new(Scheme::new(1)), 0);
        assert!(core.spawn_listener(link).is_none());
    }

    #[test]
    fn a_core_that_listens_is_given_all_three_connector_routes() {
        let mut core = StateCore::new();
        core.register(Box::new(Probe));
        core.install_connector_receiver();

        let connector = &core.dispatchers["Connector"];
        assert_eq!(connector["connected"].len(), 1);
        assert_eq!(connector["disconnecting"].len(), 1);
        assert_eq!(connector["disconnected"].len(), 1);
    }

    #[test]
    fn installing_the_connector_twice_installs_it_once() {
        let mut core = StateCore::new();
        core.register(Box::new(Probe));
        core.install_connector_receiver();
        core.install_connector_receiver();

        assert_eq!(core.dispatchers["Connector"]["disconnected"].len(), 1);
    }

    /// Emits when it is dropped.
    struct Parting(Link);
    impl Drop for Parting {
        fn drop(&mut self) {
            self.0.emitted(Signal::new("Gate", "parted"));
        }
    }

    /// Run a listener for the one handler `dispatcher` over `ping`, the last signal of a topology
    /// that is stopping, and give what `Gate`'s listener then finds first in its queue.
    ///
    /// If `ping` were counted before anything is emitted, the topology would close, and from then
    /// on `Gate`, component 1, would be refused.
    async fn first_heard_from_the_last_signal(
        link: Link,
        scheme: &Arc<Scheme>,
        dispatcher: Box<dyn SignalDispatcher>,
        ping: Signal,
    ) -> Option<String> {
        let (live, mut heard) = mpsc::unbounded_channel();
        scheme.delivery.wire(vec![vec![], vec![live]]);
        let mut core = StateCore::new();
        core.register(dispatcher);
        scheme.trigger(Sending { from: 0, copies: 1 });
        core.sender().send(ping).unwrap();

        Link::new(scheme, 0).stop_asked();
        let listener = core.spawn_listener(link).expect("it listens to Pinger");
        drop(core); // the last sender: the queue ends after its one signal, and so does the listener
        listener.finished().await;

        heard.try_recv().ok().map(|signal| signal.route)
    }

    /// The topology is stopping, so counting the signal first would close the topology, and what its
    /// parameter emits would be refused.
    #[tokio::test]
    async fn what_a_dropped_parameter_emits_still_goes_out() {
        let scheme = Arc::new(Scheme::new(2));
        let link = Link::new(&scheme, 1);
        let ping = Signal::new("Pinger", "ping").with_param("parting", Parting(link.clone()));

        let heard = first_heard_from_the_last_signal(link, &scheme, Box::new(Probe), ping).await;

        assert_eq!(heard.as_deref(), Some("parted"));
    }

    /// A handler of `Pinger.ping` that emits `Gate.answered`.
    struct Answers(Link);

    #[async_trait::async_trait]
    impl SignalDispatcher for Answers {
        fn channel(&self) -> &'static str {
            "Pinger"
        }

        fn route(&self) -> &'static str {
            "ping"
        }

        async fn dispatch(&self, _signal: &Signal) {
            self.0.emitted(Signal::new("Gate", "answered"));
        }
    }

    /// The topology is stopping, so counting the signal before its handler has returned would close
    /// the topology, and what the handler emits would be refused.
    #[tokio::test]
    async fn what_a_handler_emits_is_counted_before_its_own_signal() {
        let scheme = Arc::new(Scheme::new(2));
        let link = Link::new(&scheme, 1);
        let answers = Box::new(Answers(link.clone()));
        let ping = Signal::new("Pinger", "ping");

        let heard = first_heard_from_the_last_signal(link, &scheme, answers, ping).await;

        assert_eq!(heard.as_deref(), Some("answered"));
    }
}
