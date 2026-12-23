// Connector module.
use crate::moments::{Accepted, Collected};
use crate::omicron::Trigger;
use crate::scheme::Topology;
use crate::AnyState;

/// What `connect()` accepts: a component, or a tuple of up to sixteen of them.
pub trait Connectable {
    /// Turn each component into a runnable state and collect them.
    fn into_states(self, vec: &mut Vec<Box<dyn AnyState>>);
}

macro_rules! impl_connectable_tuple {
    ($($T:ident),+) => {
        impl<$($T: Connectable),+> Connectable for ($($T,)+) {
            #[allow(non_snake_case)]
            fn into_states(self, vec: &mut Vec<Box<dyn AnyState>>) {
                let ($($T,)+) = self;
                $($T.into_states(vec);)+
            }
        }
    };
}

impl_connectable_tuple!(T1);
impl_connectable_tuple!(T1, T2);
impl_connectable_tuple!(T1, T2, T3);
impl_connectable_tuple!(T1, T2, T3, T4);
impl_connectable_tuple!(T1, T2, T3, T4, T5);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15);
impl_connectable_tuple!(T1, T2, T3, T4, T5, T6, T7, T8, T9, T10, T11, T12, T13, T14, T15, T16);

impl Connectable for () {
    fn into_states(self, _vec: &mut Vec<Box<dyn AnyState>>) {}
}

#[objectspell::emitter]
pub trait Connector {
    /// The lifecycle point emits this by name, so nothing calls the method.
    #[allow(dead_code)]
    pub(crate) async fn connected();
    /// The lifecycle point emits this by name, so nothing calls the method.
    #[allow(dead_code)]
    pub(crate) async fn disconnecting();
    /// The lifecycle point emits this by name, so nothing calls the method.
    #[allow(dead_code)]
    pub(crate) async fn disconnected();
}

/// Starts and stops a topology.
///
/// `connect` checks the wiring, queues `connected`, and starts every component. It does not
/// return until the topology has shut down, so it is normally the whole program.
/// [`disconnect`](Connector::disconnect) announces the end with `disconnecting`. Once the topology
/// is silent, `disconnected` goes out, and `connect` returns after that signal's handlers.
#[objectspell::state]
pub struct Connector {}

impl Connector {
    /// Create a Connector.
    pub fn new() -> Self {
        Self {
            ..Default::default()
        }
    }

    /// Check the wiring, connect every State to the emitters it listens to, queue
    /// `connected`, and start them.
    ///
    /// Does not return until the topology has shut down, so it is normally the whole program.
    /// That is when [`disconnect`](Connector::disconnect) has been called and the topology has
    /// fallen silent: no signal is queued and no handler runs. Whoever finds that silence sends
    /// `disconnected`, the last signal, and `connect` returns once every handler of it has
    /// returned. A topology that never falls silent never ends, and there is no time limit.
    ///
    /// `connected` is queued before any component can emit and before any listener starts, so it
    /// is first in every queue. A topology whose wiring is wrong is rejected before anything
    /// starts, and one with no listener at all returns at once.
    ///
    /// Dropping the future does not stop the topology: its listeners keep running, and
    /// `disconnected` still goes out if it is later disconnected and falls silent. A component
    /// that listens to nothing is dropped with the future.
    pub async fn connect<C: Connectable>(self, components: C) -> Result<(), crate::WiringError> {
        // The Connector comes first: the points know its signals by that. The others are collected
        // on their own, so that no `Connectable` can put a component in front of it.
        let connector = self.into_state();
        let mut collected = Vec::new();
        components.into_states(&mut collected);
        let mut states = vec![connector];
        states.append(&mut collected);
        // `states` keeps every component alive until this returns.
        let components: Vec<&dyn AnyState> = states.iter().map(|state| state.as_ref()).collect();
        let topology = Topology::new(&components);

        // Check. Nothing has been wired or started yet, so a rejected topology leaves no trace.
        topology.trigger(Collected {
            components: &components,
        });
        if let Some(mistake) = topology.verdict() {
            return Err(mistake);
        }

        // Wire the queues, queue `connected`, link the components and start the listeners.
        let links = topology.links();
        topology.trigger(Accepted {
            components: &components,
            links,
        });

        topology.finished().await;
        Ok(())
    }

    /// Announce that the topology is shutting down: emit `disconnecting`.
    ///
    /// This stops nothing. Every component is still connected, handles what is queued and what
    /// is emitted from now on, and hears what the others emit, `disconnecting` handlers
    /// included. `disconnected` goes out once the topology is silent, and
    /// [`connect`](Connector::connect) returns after that signal's handlers. Stop whatever brings
    /// work in from outside (servers, timers, spawned tasks) in a `disconnecting` handler.
    ///
    /// It acts once: a second call, from anywhere, does nothing.
    pub async fn disconnect(&self) {
        if let Some(link) = self.emitter_core.link() {
            link.stop_asked();
        }
    }
}

/// What `disconnect()` does to a broadcast that is already under way.
///
/// Here rather than in `tests/` because it needs `scheme::pause`, which exists only in this
/// crate's own test build. Components are declared at module scope, as the `receiver` macro
/// requires, and this binary's `Connector` receives `Relay`: any other topology connected in
/// this crate's unit tests must contain one. There is one test, because the binary has one
/// hook slot and one set of `Connector` receivers.
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use super::Connector;
    use crate::scheme::pause;

    /// What `Witness` handled. Behind an `Arc` because `connect()` consumes the components.
    type Log = Arc<Mutex<Vec<String>>>;

    /// How far the Connector has got with stopping the topology.
    #[derive(Clone, Copy, PartialEq)]
    enum Stopping {
        NotYet,
        Disconnecting,
        Disconnected,
    }

    static STOPPING: Mutex<Stopping> = Mutex::new(Stopping::NotYet);
    static STOPPING_CHANGED: Condvar = Condvar::new();

    fn reach(stage: Stopping) {
        *STOPPING.lock().unwrap() = stage;
        STOPPING_CHANGED.notify_all();
    }

    /// Hold a half-sent broadcast until `disconnect()` has returned.
    ///
    /// If `disconnect()` waits for the broadcast it cannot return, so once the Connector is
    /// disconnecting this gives up after a moment and lets the broadcast finish.
    fn wait_for_disconnect() {
        let stopping = STOPPING.lock().unwrap();

        // A guard, not a wait: the Connector gets here in well under a millisecond.
        let (stopping, _) = STOPPING_CHANGED
            .wait_timeout_while(stopping, Duration::from_secs(5), |stage| {
                *stage == Stopping::NotYet
            })
            .unwrap();

        let _ = STOPPING_CHANGED
            .wait_timeout_while(stopping, Duration::from_millis(200), |stage| {
                *stage != Stopping::Disconnected
            })
            .unwrap();
    }

    /// Hold `Connector.connected` for 50 ms between each two of its sends, and `Source.happened`
    /// and `Relay.completed` after their first send, once each.
    fn hold_the_lifecycle_and_two_broadcasts() {
        let held = Mutex::new(Vec::new());

        pause::set(move |signal| {
            if signal.channel == "Connector" && signal.route == "connected" {
                tokio::task::block_in_place(|| std::thread::sleep(Duration::from_millis(50)));
                return;
            }

            if !matches!(signal.channel.as_str(), "Source" | "Relay") {
                return;
            }

            {
                let mut held = held.lock().unwrap();
                if held.contains(&signal.channel) {
                    return;
                }
                held.push(signal.channel.clone());
            }

            // The receiver just woken sits in this worker's own queue. Handing the worker's
            // tasks to another thread first is what lets it run while this one is held.
            tokio::task::block_in_place(wait_for_disconnect);
        });
    }

    #[objectspell::emitter]
    pub trait Source {
        async fn happened(message: String);
    }

    #[objectspell::state]
    pub struct Source {}

    #[objectspell::receiver]
    impl Connector for Source {
        async fn connected(&self) {
            self.happened("happened".to_string()).await;
        }

        async fn disconnecting(&self) {}

        async fn disconnected(&self) {}
    }

    #[objectspell::emitter]
    pub trait Relay {
        async fn completed();
    }

    #[objectspell::state]
    pub struct Relay {}

    #[objectspell::receiver]
    impl Source for Relay {
        async fn happened(&self, _message: String) {
            self.completed().await;
        }
    }

    #[objectspell::state]
    pub struct Witness {
        pub log: Log,
    }

    #[objectspell::receiver]
    impl Connector for Witness {
        async fn connected(&self) {
            self.log.lock().unwrap().push("connected".to_string());
        }

        async fn disconnecting(&self) {}

        async fn disconnected(&self) {}
    }

    #[objectspell::receiver]
    impl Source for Witness {
        async fn happened(&self, message: String) {
            self.log.lock().unwrap().push(message);
        }
    }

    #[objectspell::receiver]
    impl Relay for Witness {
        async fn completed(&self) {
            self.log.lock().unwrap().push("completed".to_string());
        }
    }

    #[objectspell::receiver]
    impl Relay for Connector {
        async fn completed(&self) {
            reach(Stopping::Disconnecting);
            self.disconnect().await;
            reach(Stopping::Disconnected);
        }
    }

    /// `Source` sends to `Relay`, then `Witness`: two hops from the Connector. `Relay` sends to
    /// the Connector, then `Witness`: one hop. Both are held between their two sends, so when
    /// the Connector disconnects, `Witness` has received neither signal yet. Its `connected`
    /// is held too, so it has not logged that either.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn lifecycle_signals_keep_their_place() {
        let log = Log::default();
        hold_the_lifecycle_and_two_broadcasts();

        let topology = Connector::new().connect((
            Source::default(),
            Relay::default(),
            Witness::init(log.clone()),
        ));

        // A deadlock guard, not a wait: a topology that hangs is a failure of its own.
        tokio::time::timeout(Duration::from_secs(10), topology)
            .await
            .expect("the topology shut down on its own")
            .expect("the topology wiring is valid");

        let handled = log.lock().unwrap().clone();
        assert_eq!(
            handled.first().map(String::as_str),
            Some("connected"),
            "Witness handled {handled:?}"
        );
        assert!(handled.contains(&"happened".to_string()), "{handled:?}");
        assert!(handled.contains(&"completed".to_string()), "{handled:?}");
    }
}
