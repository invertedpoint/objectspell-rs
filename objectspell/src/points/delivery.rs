//! Delivery: puts a component's signal into every queue that listens to it, a copy into each but
//! the last, which gets the signal itself. It refuses once the topology is closed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use tokio::sync::mpsc::UnboundedSender;

use crate::moments::{Accepted, Closed, Emitted, NotSent, Refused, Sending, Sent, CONNECTOR};
use crate::omicron::{On, Trigger};
use crate::signal::Signal;

/// Knows each component's queues, and sends a signal to all of them.
///
/// After the close only the Connector's signals still go out, which is how `disconnected` reaches
/// the listeners. Every other emitter is refused.
pub(crate) struct Delivery {
    queues: OnceLock<Vec<Vec<UnboundedSender<Signal>>>>,
    closed: AtomicBool,
}

impl Delivery {
    /// A delivery with no queues, not closed.
    pub(crate) fn new() -> Self {
        Self {
            queues: OnceLock::new(),
            closed: AtomicBool::new(false),
        }
    }

    /// Set the queues: one list per component, the senders of the listeners to its signals. They
    /// are set once: a second call is a mistake in this crate, and changes nothing.
    pub(crate) fn wire(&self, queues: Vec<Vec<UnboundedSender<Signal>>>) {
        let first = self.queues.set(queues).is_ok();
        debug_assert!(first, "delivery is wired once");
    }

    /// The queues of component `from`: empty before `wire`.
    pub(crate) fn queues(&self, from: usize) -> &[UnboundedSender<Signal>] {
        self.queues
            .get()
            .and_then(|all| all.get(from))
            .map_or(&[], Vec::as_slice)
    }
}

impl<S> On<Accepted<'_>, S> for Delivery {
    fn on(&self, moment: &Accepted<'_>, _scheme: &S) {
        let listeners: Vec<_> = moment
            .components
            .iter()
            .filter_map(|component| Some((component.queue()?, &component.facts().channels)))
            .collect();

        // For each emitter, the queues of the components that listen to its name, in component
        // order.
        let queues = moment
            .components
            .iter()
            .map(|emitter| {
                let name = &emitter.facts().name;
                listeners
                    .iter()
                    .filter(|(_, channels)| channels.contains(name))
                    .map(|(queue, _)| queue.clone())
                    .collect()
            })
            .collect();

        self.wire(queues);
    }
}

impl<S> On<Closed, S> for Delivery {
    fn on(&self, _moment: &Closed, _scheme: &S) {
        self.closed.store(true, Ordering::SeqCst);
    }
}

impl<S> On<Emitted, S> for Delivery
where
    S: Trigger<Sending>
        + for<'a> Trigger<Sent<'a>>
        + Trigger<NotSent>
        + for<'a> Trigger<Refused<'a>>,
{
    fn on(&self, moment: &Emitted, scheme: &S) {
        let queues = self.queues(moment.from);
        let Some((last, others)) = queues.split_last() else {
            return;
        };
        let Some(signal) = moment.signal.take() else {
            return;
        };

        if self.closed.load(Ordering::SeqCst) && moment.from != CONNECTOR {
            scheme.trigger(Refused { signal: &signal });
            return;
        }

        // All the copies, before the first goes out: a handler that wakes on the first one
        // must not find the topology silent while the rest are still to be sent.
        scheme.trigger(Sending {
            from: moment.from,
            copies: queues.len() as u64,
        });

        for queue in others {
            if queue.send(signal.clone()).is_err() {
                // A dead or stopped queue: the copy never existed.
                scheme.trigger(NotSent { from: moment.from });
            } else {
                scheme.trigger(Sent { signal: &signal });
            }
        }

        // The last listener gets the signal itself: one copy less for every signal.
        if let Err(unsent) = last.send(signal) {
            // Taken back first: a parameter may panic as it is dropped, and the count must be right
            // by then.
            scheme.trigger(NotSent { from: moment.from });
            drop(unsent);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

    use super::Delivery;
    use crate::any_state::AnyState;
    use crate::moments::{Accepted, Closed, Emitted, NotSent, Refused, Sending, Sent, CONNECTOR};
    use crate::omicron::{On, Trigger};
    use crate::points::{Part, Recorder};
    use crate::signal::Signal;

    fn opened(from: usize) -> Emitted {
        Emitted::new(from, Signal::new("Gate", "opened"))
    }

    fn live() -> (UnboundedSender<Signal>, UnboundedReceiver<Signal>) {
        unbounded_channel()
    }

    fn dead() -> UnboundedSender<Signal> {
        unbounded_channel().0
    }

    #[test]
    fn each_emitter_gets_its_listeners_queues_in_component_order() {
        let parts = [
            Part::new("Connector", &["Gate"]),
            Part::new("Gate", &[]),
            Part::new("Left", &["Gate", "Connector"]),
            Part::new("Right", &["Gate", "Connector"]),
        ];
        let components: Vec<&dyn AnyState> =
            parts.iter().map(|part| part as &dyn AnyState).collect();
        let delivery = Delivery::new();
        delivery.on(
            &Accepted {
                components: &components,
                links: Vec::new(),
            },
            &Recorder::default(),
        );

        let are = |from: usize, listeners: &[usize]| {
            let queues = delivery.queues(from);
            queues.len() == listeners.len()
                && queues
                    .iter()
                    .zip(listeners)
                    .all(|(queue, &number)| queue.same_channel(&parts[number].sender))
        };
        assert!(are(1, &[0, 2, 3]), "Gate's listeners, in component order");
        assert!(are(0, &[2, 3]), "the Connector's listeners");
    }

    #[test]
    fn copies_go_out_in_list_order_and_a_failed_one_is_not_sent() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let ((first, mut first_queue), (last, mut last_queue)) = (live(), live());
        delivery.wire(vec![vec![], vec![dead(), first, last]]);
        delivery.on(&opened(1), &scheme);
        assert_eq!(
            scheme.taken(),
            ["sending 3 from 1", "not sent from 1", "sent Gate.opened"]
        );
        assert_eq!(first_queue.try_recv().unwrap().route, "opened");
        assert_eq!(last_queue.try_recv().unwrap().route, "opened");
    }

    #[test]
    fn the_last_listener_gets_the_signal_itself_and_the_others_get_copies() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let ((first, mut first_queue), (last, mut last_queue)) = (live(), live());
        delivery.wire(vec![vec![], vec![first, last]]);
        let signal = Signal::new("Gate", "opened");
        // Where the signal keeps its channel's name. A copy keeps its own somewhere else.
        let own = signal.channel.as_ptr();

        delivery.on(&Emitted::new(1, signal), &scheme);

        assert_ne!(first_queue.try_recv().unwrap().channel.as_ptr(), own);
        assert_eq!(last_queue.try_recv().unwrap().channel.as_ptr(), own);
    }

    #[test]
    fn a_last_copy_that_fails_is_not_sent_either() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let (sender, mut queue) = live();
        delivery.wire(vec![vec![], vec![sender, dead()]]);
        delivery.on(&opened(1), &scheme);
        assert_eq!(
            scheme.taken(),
            ["sending 2 from 1", "sent Gate.opened", "not sent from 1"]
        );
        assert_eq!(queue.try_recv().unwrap().route, "opened");
    }

    /// Panics when it is dropped.
    struct Fuse;
    impl Drop for Fuse {
        fn drop(&mut self) {
            panic!("a parameter that panics when it is dropped");
        }
    }

    /// A dead queue gives the signal back, and delivery drops it. A copy that is still counted by then
    /// would stay counted, and the topology could never close.
    #[test]
    fn a_parameter_that_panics_when_dropped_leaves_no_failed_copy_counted() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        delivery.wire(vec![vec![], vec![dead()]]);
        let signal = Signal::new("Gate", "opened").with_param("fuse", Fuse);

        let result = catch_unwind(AssertUnwindSafe(|| {
            delivery.on(&Emitted::new(1, signal), &scheme);
        }));

        assert!(result.is_err());
        assert_eq!(scheme.taken(), ["sending 1 from 1", "not sent from 1"]);
    }

    #[test]
    fn a_closed_topologys_emitters_refuse_to_send() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let (sender, mut queue) = live();
        delivery.wire(vec![vec![], vec![sender]]);
        delivery.on(&Closed, &scheme);
        delivery.on(&opened(1), &scheme);
        assert_eq!(scheme.taken(), ["refused Gate.opened"]);
        assert!(queue.try_recv().is_err());
    }

    #[test]
    fn closing_is_seen_by_every_emitter() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let (sender, _queue) = live();
        delivery.wire(vec![vec![], vec![sender.clone()], vec![sender]]);
        delivery.on(&Closed, &scheme);
        delivery.on(&opened(1), &scheme);
        delivery.on(&opened(2), &scheme);
        assert_eq!(
            scheme.taken(),
            ["refused Gate.opened", "refused Gate.opened"]
        );
    }

    #[test]
    fn the_lifecycle_emitter_sends_after_the_topology_is_closed() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let (sender, mut queue) = live();
        delivery.wire(vec![vec![sender]]);
        delivery.on(&Closed, &scheme);
        delivery.on(&opened(CONNECTOR), &scheme);
        assert_eq!(scheme.taken(), ["sending 1 from 0"]);
        assert_eq!(queue.try_recv().unwrap().route, "opened");
    }

    #[test]
    fn an_emitter_nobody_listens_to_does_nothing_even_after_the_close() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        delivery.wire(vec![vec![], vec![]]);
        delivery.on(&opened(1), &scheme);
        delivery.on(&Closed, &scheme);
        delivery.on(&opened(1), &scheme);
        assert!(scheme.taken().is_empty());
    }

    /// Notes, when copies are counted, how many there are and whether both queues are still empty.
    struct Watching {
        queues: [UnboundedReceiver<Signal>; 2],
        counted: RefCell<Vec<(u64, bool)>>,
    }
    impl Trigger<Sending> for Watching {
        fn trigger(&self, moment: Sending) {
            let empty = self.queues.iter().all(UnboundedReceiver::is_empty);
            self.counted.borrow_mut().push((moment.copies, empty));
        }
    }
    impl Trigger<Sent<'_>> for Watching {
        fn trigger(&self, _moment: Sent<'_>) {}
    }
    impl Trigger<NotSent> for Watching {
        fn trigger(&self, _moment: NotSent) {}
    }
    impl Trigger<Refused<'_>> for Watching {
        fn trigger(&self, _moment: Refused<'_>) {}
    }

    #[test]
    fn every_copy_is_counted_before_the_first_goes_out() {
        let delivery = Delivery::new();
        let ((first, first_queue), (second, second_queue)) = (live(), live());
        let scheme = Watching {
            queues: [first_queue, second_queue],
            counted: RefCell::new(Vec::new()),
        };
        delivery.wire(vec![vec![], vec![first, second]]);

        delivery.on(&opened(1), &scheme);

        assert_eq!(*scheme.counted.borrow(), [(2, true)]);
        assert!(scheme.queues.iter().all(|queue| queue.len() == 1));
    }
}
