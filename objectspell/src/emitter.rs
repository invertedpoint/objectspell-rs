use std::sync::Arc;

use tokio::sync::mpsc;

use crate::signal::Signal;
use crate::topology::{Count, Topology};

/// Core emitter infrastructure. Broadcasts signals to connected receivers.
///
/// Each emitter has a channel name (the name of the component it belongs to) and a list of
/// senders, one per receiver connected to it. It shares one [`Topology`] with every emitter
/// wired alongside it, and counts the copies of every signal it queues there, so that the
/// Connector can tell when nothing is left in flight.
pub struct EmitterCore {
    /// The name signals from this emitter travel under: the component's own name.
    pub channel_name: String,
    senders: Vec<mpsc::UnboundedSender<Signal>>,
    /// Set with the first receiver. An emitter with nobody to send to has no topology, and a
    /// broadcast from it does nothing.
    topology: Option<Topology>,
    /// How many copies this emitter has queued. Taken from the topology with the first receiver.
    sent: Option<Arc<Count>>,
    /// The Connector's emitter, which may send after the topology is closed: that is how
    /// `disconnected` goes out.
    lifecycle: bool,
}

impl EmitterCore {
    /// Create an emitter that broadcasts under the given component name.
    pub fn new(channel_name: impl Into<String>) -> Self {
        Self {
            channel_name: channel_name.into(),
            senders: Vec::new(),
            topology: None,
            sent: None,
            lifecycle: false,
        }
    }

    /// Connect a receiver to this emitter by providing its sender, within `topology`.
    ///
    /// Every emitter wired by one `connect()` is given the same topology. The first receiver
    /// also gives this emitter its count in it.
    pub fn connect(&mut self, sender: mpsc::UnboundedSender<Signal>, topology: &Topology) {
        self.senders.push(sender);

        if self.sent.is_none() {
            self.sent = Some(topology.emitter());
            self.topology = Some(topology.clone());
        }
    }

    /// Make this the Connector's emitter, which may still send once the topology is closed.
    pub(crate) fn mark_lifecycle(&mut self) {
        self.lifecycle = true;
    }

    /// The topology this emitter was wired into, if it has any receiver.
    pub(crate) fn topology(&self) -> Option<&Topology> {
        self.topology.as_ref()
    }

    /// Broadcast a signal to all connected receivers.
    ///
    /// Each copy is counted before it is queued, so the topology is never silent while a
    /// broadcast is part-way through its receivers. Once the topology is closed nothing is sent
    /// and a line goes to stderr, unless this is the Connector's emitter. Without a topology,
    /// which means without receivers, this does nothing.
    pub fn broadcast(&self, signal: Signal) {
        let (Some(topology), Some(sent)) = (&self.topology, &self.sent) else {
            return;
        };

        if topology.is_closed() && !self.lifecycle {
            eprintln!("{}", refusal(&signal));
            return;
        }

        // All the copies, before the first goes out: a handler that wakes on the first one
        // must not find the topology silent while the rest are still to be sent.
        sent.add(self.senders.len() as u64);

        for sender in &self.senders {
            if sender.send(signal.clone()).is_err() {
                // A dead or stopped queue: the copy never existed.
                sent.take_back();
                if topology.is_stopping() {
                    topology.wake();
                }
            }

            #[cfg(test)]
            pause::after_send(&signal);
        }
    }
}

/// The line printed when a signal is emitted after the topology is closed.
///
/// The topology closes only when nothing is queued and no handler runs, so a signal that
/// reaches this was emitted from a `disconnected` handler, or by a timer or task that was not
/// stopped on `disconnecting`.
pub(crate) fn refusal(signal: &Signal) -> String {
    format!(
        "{}.{} was emitted after disconnected and was not delivered",
        signal.channel, signal.route
    )
}

/// Lets a test hold a broadcast between two of its sends.
///
/// That gap is where another thread can act on a signal its other receivers do not have yet.
/// It is far too short to hit by chance, so a test that depends on it opens it by hand. There
/// is one slot for the whole unit-test binary, so one test at a time may set a hook.
#[cfg(test)]
pub(crate) mod pause {
    use std::sync::{Arc, Mutex, PoisonError};

    use crate::signal::Signal;

    type Hook = Arc<dyn Fn(&Signal) + Send + Sync>;

    static HOOK: Mutex<Option<Hook>> = Mutex::new(None);

    /// Call `hook` after every send of every broadcast, on the sending thread.
    pub(crate) fn set(hook: impl Fn(&Signal) + Send + Sync + 'static) {
        *HOOK.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    pub(super) fn after_send(signal: &Signal) {
        // Cloned out first: a hook may block, and must not hold this lock while it does.
        let hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner).clone();

        if let Some(hook) = hook {
            hook(signal);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// An emitter named `Gate` with one live receiver. Not `Connector`, `Source` or `Relay`:
    /// the pause hook in this binary acts on those.
    fn gate(topology: &Topology) -> (EmitterCore, mpsc::UnboundedReceiver<Signal>) {
        let (sender, queue) = mpsc::unbounded_channel();
        let mut core = EmitterCore::new("Gate");
        core.connect(sender, topology);
        (core, queue)
    }

    #[test]
    fn a_closed_topologys_emitters_refuse_to_send() {
        let topology = Topology::new();
        let (core, mut queue) = gate(&topology);

        topology.close();
        core.broadcast(Signal::new("Gate", "opened"));

        assert!(queue.try_recv().is_err(), "sent after the topology closed");
        assert!(topology.is_quiet(), "a refused signal is not counted");
    }

    #[test]
    fn the_lifecycle_emitter_sends_after_the_topology_is_closed() {
        let topology = Topology::new();
        let (mut core, mut queue) = gate(&topology);
        core.mark_lifecycle();

        topology.close();
        core.broadcast(Signal::new("Gate", "opened"));

        assert_eq!(queue.try_recv().unwrap().route, "opened");
        assert!(!topology.is_quiet(), "the copy it queued is counted");
    }

    #[test]
    fn the_refusal_line_names_the_signals_channel_and_route() {
        assert_eq!(
            refusal(&Signal::new("Closer", "goodbye")),
            "Closer.goodbye was emitted after disconnected and was not delivered"
        );
    }

    #[tokio::test]
    async fn a_failed_send_takes_its_count_back_and_wakes_a_stopping_topology() {
        let topology = Topology::new();
        let handled = topology.listener();
        let (mut core, mut queue) = gate(&topology);
        let (dead_sender, dead_queue) = mpsc::unbounded_channel();
        core.connect(dead_sender, &topology);
        drop(dead_queue);

        topology.stop();
        core.broadcast(Signal::new("Gate", "opened"));
        assert!(
            !topology.is_quiet(),
            "the live copy is queued and not handled"
        );

        // The live copy is received and counted. Nothing else is outstanding, unless the copy
        // that failed to send is still counted.
        assert_eq!(queue.try_recv().unwrap().route, "opened");
        handled.add(1);
        assert!(
            topology.is_quiet(),
            "the failed copy's count was taken back"
        );

        // The failed send poked `changed()`, and the poke was kept for this wait.
        tokio::time::timeout(Duration::from_secs(5), topology.changed())
            .await
            .expect("a failed send woke the topology while it was stopping");
    }
}
