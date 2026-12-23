//! The scheme: it holds every point, and lists who reacts to each moment and in what order.
//!
//! This is the only place that names every point. A point never names another: it triggers a
//! moment, and the list here says who hears it. The order of a list is the order of the reactions,
//! and a moment triggered inside one is handled completely before the next point in the list runs.
//!
//! A topology starts like this. `connect()` triggers `Collected`, and validation checks the
//! wiring. If it finds no mistake, `connect()` triggers `Accepted`: delivery finds the queues of
//! each emitter, lifecycle emits `connected`, and listeners gives each component its link and then
//! starts the listeners.
//!
//! A topology stops like this. `StopAsked` moves phase to stopping, and phase triggers `Stopping`:
//! lifecycle emits `disconnecting`, and the ledger starts to look for silence. Once everything
//! sent has been handled the ledger triggers `Quiet`, and phase closes the topology and triggers
//! `Closed`: delivery refuses every signal but the Connector's, and lifecycle emits
//! `disconnected`. A listener that dies triggers `ListenerDied`, so that silence does not wait for
//! it.

use std::sync::Arc;

use crate::any_state::AnyState;
use crate::link::Link;
use crate::moments::{
    Accepted, Closed, Collected, Emitted, Handled, ListenerDied, NotSent, Quiet, Refused, Sending,
    Sent, StopAsked, Stopping, Unrouted,
};
use crate::omicron::{On, Trigger};
use crate::points::delivery::Delivery;
use crate::points::drain::Drain;
use crate::points::ledger::Ledger;
use crate::points::lifecycle::Lifecycle;
use crate::points::listeners::Listeners;
use crate::points::phase::Phase;
use crate::points::report::Report;
use crate::points::validation::Validation;
use crate::wiring::WiringError;

/// Every point of one topology.
pub(crate) struct Scheme {
    pub(crate) validation: Validation,
    pub(crate) delivery: Delivery,
    pub(crate) lifecycle: Lifecycle,
    pub(crate) listeners: Listeners,
    pub(crate) ledger: Ledger,
    pub(crate) phase: Phase,
    pub(crate) drain: Drain,
    pub(crate) report: Report,
}

impl Scheme {
    /// The points of a topology of `components` components, none of them wired yet.
    pub(crate) fn new(components: usize) -> Self {
        Self {
            validation: Validation::new(),
            delivery: Delivery::new(),
            lifecycle: Lifecycle,
            listeners: Listeners::new(),
            ledger: Ledger::new(components),
            phase: Phase::new(),
            drain: Drain::new(),
            report: Report,
        }
    }
}

/// What `connect()` and `validate()` hold: the scheme of a topology of their own. It triggers only
/// `Collected` and `Accepted`, and reads back what they need to return.
pub(crate) struct Topology {
    scheme: Arc<Scheme>,
    components: usize,
}

impl Topology {
    /// A topology of these components, none of them wired yet.
    pub(crate) fn new(components: &[&dyn AnyState]) -> Self {
        Self {
            scheme: Arc::new(Scheme::new(components.len())),
            components: components.len(),
        }
    }

    /// The first mistake validation found, if any.
    pub(crate) fn verdict(&self) -> Option<WiringError> {
        self.scheme.validation.take()
    }

    /// A link for each component, in component order.
    pub(crate) fn links(&self) -> Vec<Link> {
        (0..self.components)
            .map(|component| Link::new(&self.scheme, component))
            .collect()
    }

    /// Wait for the close, then for every listener, then for every task drain started.
    ///
    /// The close comes first because listeners can all die before anyone calls `disconnect()`, and
    /// `connect()` waits for that call. With no listener nothing ever runs, so there is nothing to
    /// wait for. A dying listener starts its drain task before its own handle resolves, so none is
    /// missed.
    pub(crate) async fn finished(&self) {
        let listeners = self.scheme.listeners.take();
        if listeners.is_empty() {
            return;
        }
        self.scheme.phase.closed().await;
        for listener in listeners {
            listener.finished().await;
        }
        for task in self.scheme.drain.take() {
            task.finished().await;
        }
    }
}

impl Trigger<Collected<'_>> for Topology {
    fn trigger(&self, moment: Collected<'_>) {
        self.scheme.trigger(moment);
    }
}

impl Trigger<Accepted<'_>> for Topology {
    fn trigger(&self, moment: Accepted<'_>) {
        self.scheme.trigger(moment);
    }
}

// Checking and starting.

impl Trigger<Collected<'_>> for Scheme {
    fn trigger(&self, moment: Collected<'_>) {
        self.validation.on(&moment, self);
    }
}

impl Trigger<Accepted<'_>> for Scheme {
    fn trigger(&self, moment: Accepted<'_>) {
        self.delivery.on(&moment, self); // 1. the queues of each emitter
        self.lifecycle.on(&moment, self); // 2. `connected`, first: no component has its link yet
        self.listeners.on(&moment, self); // 3. a link for each component, then the listeners
    }
}

// Each signal.

impl Trigger<Emitted> for Scheme {
    fn trigger(&self, moment: Emitted) {
        self.delivery.on(&moment, self);
    }
}

impl Trigger<Sending> for Scheme {
    fn trigger(&self, moment: Sending) {
        self.ledger.on(&moment, self);
    }
}

/// No point reacts. In tests, the pause hook runs here.
impl Trigger<Sent<'_>> for Scheme {
    #[cfg_attr(not(test), allow(unused_variables))]
    fn trigger(&self, moment: Sent<'_>) {
        #[cfg(test)]
        pause::after_send(moment.signal);
    }
}

impl Trigger<NotSent> for Scheme {
    fn trigger(&self, moment: NotSent) {
        self.ledger.on(&moment, self);
    }
}

impl Trigger<Refused<'_>> for Scheme {
    fn trigger(&self, moment: Refused<'_>) {
        self.report.on(&moment, self);
    }
}

impl Trigger<Handled<'_>> for Scheme {
    fn trigger(&self, moment: Handled<'_>) {
        self.ledger.on(&moment, self);
    }
}

impl Trigger<Unrouted<'_>> for Scheme {
    fn trigger(&self, moment: Unrouted<'_>) {
        self.report.on(&moment, self);
    }
}

impl Trigger<ListenerDied> for Scheme {
    fn trigger(&self, moment: ListenerDied) {
        // The signal in hand is counted before the queue is given away. Either order would end the
        // same: whoever counts last finds the silence.
        self.ledger.on(&moment, self);
        self.drain.on(&moment, self);
    }
}

// Stopping.

impl Trigger<StopAsked> for Scheme {
    fn trigger(&self, moment: StopAsked) {
        self.phase.on(&moment, self);
    }
}

impl Trigger<Stopping> for Scheme {
    fn trigger(&self, moment: Stopping) {
        // Lifecycle first: `disconnecting` is counted before anyone looks for silence. The other
        // way round, a topology with nothing in flight would close first, and `disconnected`
        // would go out ahead of `disconnecting`.
        self.lifecycle.on(&moment, self);
        self.ledger.on(&moment, self);
    }
}

impl Trigger<Quiet> for Scheme {
    fn trigger(&self, moment: Quiet) {
        self.phase.on(&moment, self);
    }
}

impl Trigger<Closed> for Scheme {
    fn trigger(&self, moment: Closed) {
        // Delivery first: everyone else is refused before `disconnected` goes out, so nothing a
        // `disconnected` handler provokes can still be sent.
        self.delivery.on(&moment, self);
        self.lifecycle.on(&moment, self);
    }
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

    /// Call `hook` between two sends of every broadcast, on the sending thread.
    pub(crate) fn set(hook: impl Fn(&Signal) + Send + Sync + 'static) {
        *HOOK.lock().unwrap_or_else(PoisonError::into_inner) = Some(Arc::new(hook));
    }

    pub(crate) fn after_send(signal: &Signal) {
        // Cloned out first: a hook may block, and must not hold this lock while it does.
        let hook = HOOK.lock().unwrap_or_else(PoisonError::into_inner).clone();

        if let Some(hook) = hook {
            hook(signal);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::task::{Context, Wake, Waker};

    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

    use super::Scheme;
    use crate::link::Link;
    use crate::signal::Signal;

    /// The links of components 0 and 1.
    fn pair() -> (Arc<Scheme>, Link, Link) {
        let scheme = Arc::new(Scheme::new(2));
        let connector = Link::new(&scheme, 0);
        let listener = Link::new(&scheme, 1);
        (scheme, connector, listener)
    }

    /// The routes queued now, taken out of the queue.
    fn taken(queue: &mut UnboundedReceiver<Signal>) -> Vec<String> {
        std::iter::from_fn(|| queue.try_recv().ok())
            .map(|signal| signal.route)
            .collect()
    }

    #[test]
    fn stopping_runs_to_disconnected_on_the_last_handled() {
        let (scheme, connector, listener) = pair();
        let (sender, mut queue) = unbounded_channel();
        scheme.delivery.wire(vec![vec![sender], vec![]]);

        connector.stop_asked();
        connector.stop_asked();
        assert_eq!(taken(&mut queue), ["disconnecting"]);

        listener.handled(&queue);
        assert_eq!(taken(&mut queue), ["disconnected"]);
    }

    /// Each send that fails looks for silence again: `disconnected` leads back to `Quiet`.
    #[test]
    fn a_dead_queue_while_stopping_ends_in_one_close() {
        let (scheme, connector, _listener) = pair();
        let (dead, _) = unbounded_channel();
        scheme.delivery.wire(vec![vec![dead], vec![]]);

        connector.stop_asked();

        assert!(scheme.phase.is_closed());
        assert_eq!(scheme.ledger.totals(), (0, 0));
    }

    /// Emits as soon as a signal lands in the queue it waits on. Tokio wakes a waiting receiver
    /// inside `send`, so this runs before the sender's next step, on the same thread.
    struct EmitsWhenWoken(Link);
    impl Wake for EmitsWhenWoken {
        fn wake(self: Arc<Self>) {
            self.0.emitted(Signal::new("Gate", "late"));
        }
    }

    #[test]
    fn a_signal_emitted_as_disconnected_lands_is_refused() {
        let (scheme, connector, listener) = pair();
        let (to_listener, mut queue) = unbounded_channel();
        let (to_other, mut other) = unbounded_channel();
        scheme
            .delivery
            .wire(vec![vec![to_listener], vec![to_other]]);
        connector.stop_asked();
        assert_eq!(taken(&mut queue), ["disconnecting"]);
        let waker = Waker::from(Arc::new(EmitsWhenWoken(listener.clone())));
        assert!(queue
            .poll_recv(&mut Context::from_waker(&waker))
            .is_pending());

        listener.handled(&queue);

        assert_eq!(taken(&mut queue), ["disconnected"]);
        assert!(taken(&mut other).is_empty());
    }
}
