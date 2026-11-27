// Connector module.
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
    /// `connect()` emits this by name, so nothing calls the method.
    #[allow(dead_code)]
    pub(crate) async fn connected();
    pub(crate) async fn disconnecting();
    /// `connect()` emits this by name, so nothing calls the method.
    #[allow(dead_code)]
    pub(crate) async fn disconnected();
}

/// Starts and stops a topology.
///
/// `connect` checks the wiring, queues `connected`, and starts every component. It does not
/// return until the topology has shut down, so it is normally the whole program.
/// [`disconnect`](Connector::disconnect) announces the end, and `connect` returns once the
/// topology is silent and every `disconnected` handler has returned.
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
    /// fallen silent: no signal is queued and no handler runs. `connect` then emits
    /// `disconnected`, the last signal, and returns once every handler of it has returned.
    /// A topology that never falls silent never ends, and there is no time limit.
    ///
    /// `connected` is queued before any listener starts, so it is first in every queue. A
    /// topology whose wiring is wrong is rejected before anything starts, and one with no
    /// listener at all returns at once.
    pub async fn connect<C: Connectable>(
        mut self,
        states_tuple: C,
    ) -> Result<(), crate::WiringError> {
        // The Connector's own emitter may still send once the topology is closed, because that
        // is how `disconnected` goes out.
        self.emitter_core.mark_lifecycle();
        let connector = self.into_state();

        let mut states_vec = Vec::new();
        states_tuple.into_states(&mut states_vec);

        let mut states_slice_vec: Vec<&dyn AnyState> = vec![connector.as_ref()];
        states_slice_vec.extend(states_vec.iter().map(|s| s.as_ref()));
        let states_slice = states_slice_vec.as_slice();

        // 0. Nothing has been wired or started yet, so a rejected topology leaves no trace.
        crate::wiring::validate(states_slice).await?;

        // 1. Collect all senders and channel names for receivers
        let mut receiver_info = Vec::new();
        for state in states_slice {
            if let Some(tx) = state.sender().await {
                let channels = state.channels().await;
                receiver_info.push((tx, channels));
            }
        }

        // 2. Wire all senders to all compatible emitters, as one topology
        let topology = crate::Topology::new();
        for state in states_slice {
            let emitter_name = state.emitter_name().await;
            for (tx, channels) in &receiver_info {
                if channels.contains(&emitter_name) {
                    state.connect_receiver(tx.clone(), &topology).await;
                }
            }
        }

        // 3. Trigger "connected" lifecycle event on the Connector. It is queued before any
        // listener starts, so it is first in every queue.
        let channel = connector.emitter_name().await;
        connector
            .broadcast(crate::Signal::new(channel.clone(), "connected"))
            .await;

        // 4. Start listeners
        let mut handles = Vec::new();
        for state in states_slice {
            if let Some(handle) = state.start_listener(&topology).await {
                handles.push(handle);
            }
        }

        // 5. Wait until `disconnect()` has been called and nothing is left in flight. With no
        // listener nothing ever runs, so there is nothing to wait for.
        if !handles.is_empty() {
            while !(topology.is_stopping() && topology.is_quiet()) {
                topology.changed().await;
            }
        }

        // 6. Close the topology, emit "disconnected", and wait for every handler of it.
        topology.close();
        connector
            .broadcast(crate::Signal::new(channel, "disconnected"))
            .await;

        for handle in handles {
            handle.finished().await;
        }

        Ok(())
    }

    /// Announce that the topology is shutting down: emit `disconnecting`.
    ///
    /// This stops nothing. Every component is still connected, handles what is queued and what
    /// is emitted from now on, and hears what the others emit, `disconnecting` handlers
    /// included. [`connect`](Connector::connect) emits `disconnected` once the topology is silent, and
    /// returns after that signal's handlers. Stop
    /// whatever brings work in from outside (servers, timers, spawned tasks) in a
    /// `disconnecting` handler.
    ///
    /// It acts once: a second call, from anywhere, does nothing.
    pub async fn disconnect(&self) {
        let Some(topology) = self.emitter_core.topology() else {
            return;
        };

        if topology.stop() {
            self.disconnecting().await;
        }

        topology.wake();
    }
}

/// What `disconnect()` does to a broadcast that is already under way.
///
/// Here rather than in `tests/` because it needs `emitter::pause`, which exists only in this
/// crate's own test build. Components are declared at module scope, as the `receiver` macro
/// requires, and this binary's `Connector` receives `Relay`: any other topology connected in
/// this crate's unit tests must contain one. There is one test, because the binary has one
/// hook slot and one set of `Connector` receivers.
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Condvar, Mutex};
    use std::time::Duration;

    use super::Connector;
    use crate::emitter::pause;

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

    /// Hold every send of `Connector.connected` for 50 ms, and `Source.happened` and
    /// `Relay.completed` after their first send, once each.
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
