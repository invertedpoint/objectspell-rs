//! Delivery: puts a component's signal into every queue that listens to it, and refuses once the
//! topology is closed.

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

        // Wired before any link is handed out: a component's own task may emit as soon as it
        // has one.
        self.wire(queues);
        for (component, link) in moment.components.iter().zip(&moment.links) {
            component.take_link(link.clone());
        }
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
        if queues.is_empty() {
            return;
        }

        if self.closed.load(Ordering::SeqCst) && moment.from != CONNECTOR {
            scheme.trigger(Refused {
                signal: &moment.signal,
            });
            return;
        }

        // All the copies, before the first goes out: a handler that wakes on the first one
        // must not find the topology silent while the rest are still to be sent.
        scheme.trigger(Sending {
            from: moment.from,
            copies: queues.len() as u64,
        });

        for queue in queues {
            if queue.send(moment.signal.clone()).is_err() {
                // A dead or stopped queue: the copy never existed.
                scheme.trigger(NotSent { from: moment.from });
            } else {
                scheme.trigger(Sent {
                    signal: &moment.signal,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::sync::Arc;

    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

    use super::Delivery;
    use crate::any_state::AnyState;
    use crate::link::Link;
    use crate::moments::{Accepted, Closed, Emitted, NotSent, Refused, Sending, Sent, CONNECTOR};
    use crate::omicron::{On, Trigger};
    use crate::points::{Part, Recorder};
    use crate::scheme::Scheme;
    use crate::signal::Signal;

    fn opened(from: usize) -> Emitted {
        Emitted {
            from,
            signal: Signal::new("Gate", "opened"),
        }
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
        let scheme = Arc::new(Scheme::new(parts.len()));
        let links = (0..parts.len())
            .map(|number| Link::new(&scheme, number))
            .collect();

        let delivery = Delivery::new();
        delivery.on(
            &Accepted {
                components: &components,
                links,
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
        for (number, part) in parts.iter().enumerate() {
            assert_eq!(part.slot.get().map(Link::component), Some(number));
        }
    }

    #[test]
    fn copies_go_out_in_list_order_and_a_failed_one_is_not_sent() {
        let (delivery, scheme) = (Delivery::new(), Recorder::default());
        let (sender, mut queue) = live();
        delivery.wire(vec![vec![], vec![dead(), sender]]);
        delivery.on(&opened(1), &scheme);
        assert_eq!(
            scheme.taken(),
            ["sending 2 from 1", "not sent from 1", "sent Gate.opened"]
        );
        assert_eq!(queue.try_recv().unwrap().route, "opened");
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
        let (sender, _queue) = live();
        delivery.wire(vec![vec![sender]]);
        delivery.on(&Closed, &scheme);
        delivery.on(&opened(CONNECTOR), &scheme);
        assert_eq!(scheme.taken(), ["sending 1 from 0", "sent Gate.opened"]);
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
