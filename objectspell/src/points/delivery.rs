//! Delivery: puts a component's signal into every queue that listens to it, and refuses once the
//! topology is closed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

use tokio::sync::mpsc::UnboundedSender;

use crate::moments::{Closed, Emitted, NotSent, Refused, Sending, Sent, CONNECTOR};
use crate::omicron::{On, Trigger};
use crate::signal::Signal;

/// Knows each component's queues, and sends a signal to all of them.
///
/// After the close only the Connector's own signals, `disconnecting` and `disconnected`, still go
/// out; every other emitter is refused.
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

    /// Set the queues: one list per component, the senders of the listeners to its signals. Set
    /// once; a second call does nothing.
    pub(crate) fn wire(&self, queues: Vec<Vec<UnboundedSender<Signal>>>) {
        let _ = self.queues.set(queues);
    }

    /// The queues of component `from`: empty before `wire`.
    pub(crate) fn queues(&self, from: usize) -> &[UnboundedSender<Signal>] {
        self.queues
            .get()
            .and_then(|all| all.get(from))
            .map_or(&[], Vec::as_slice)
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
    use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

    use super::Delivery;
    use crate::moments::{Closed, Emitted, CONNECTOR};
    use crate::omicron::On;
    use crate::points::Recorder;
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
}
