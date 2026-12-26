//! Drain: empties the queue of a listener that has died, counting what is left as handled.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Mutex, PoisonError};

use crate::listener::ListenerHandle;
use crate::moments::ListenerDied;
use crate::omicron::On;

/// Starts one task for each dead listener's queue, and keeps the tasks for `connect()` to wait
/// for.
///
/// It reacts while a thread unwinds, so nothing in the reaction may panic.
pub(crate) struct Drain {
    tasks: Mutex<Vec<ListenerHandle>>,
}

impl Drain {
    /// A drain that has started no task.
    pub(crate) fn new() -> Self {
        Self {
            tasks: Mutex::new(Vec::new()),
        }
    }

    /// The tasks started so far, which are forgotten.
    pub(crate) fn take(&self) -> Vec<ListenerHandle> {
        std::mem::take(&mut *self.tasks.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

impl<S> On<ListenerDied, S> for Drain {
    fn on(&self, moment: &ListenerDied, _scheme: &S) {
        let Some(mut queue) = moment.queue.take() else {
            return;
        };
        let link = moment.link.clone();

        // The queue is closed, but delivery still holds senders to it. On a closed queue tokio's
        // `recv()` returns `None` only once no send is still under way, so this loop counts a
        // late send too, and then ends.
        let task = ListenerHandle::spawn(async move {
            while let Some(signal) = queue.recv().await {
                // Dropped before it is counted, because a parameter's own `Drop` may emit. It may
                // also panic, and then the rest of the queue still has to be counted, or the
                // topology would never fall silent.
                let _ = catch_unwind(AssertUnwindSafe(|| drop(signal)));
                link.handled(&queue);
            }
        });

        // Locked only now. On a runtime that is shutting down, `spawn` drops the task at once, and
        // the queue with it: a signal's parameters may then run code of their own, which must not
        // happen under a lock.
        self.tasks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(task);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::mpsc::unbounded_channel;
    use tokio::task::yield_now;
    use tokio::time::timeout;

    use crate::link::Link;
    use crate::moments::Sending;
    use crate::omicron::Trigger;
    use crate::scheme::Scheme;
    use crate::signal::Signal;

    /// A scheme for two components, and the link of component 1, which listens.
    fn listening() -> (Arc<Scheme>, Link) {
        let scheme = Arc::new(Scheme::new(2));
        let listener = Link::new(&scheme, 1);
        (scheme, listener)
    }

    /// Wait for the one task drain started. The wait is bounded: a task that never ends is a
    /// failed assertion, not a hang.
    async fn finish(scheme: &Scheme) {
        let tasks = scheme.drain.take();
        assert_eq!(tasks.len(), 1, "drain started one task");
        for task in tasks {
            timeout(Duration::from_secs(5), task.finished())
                .await
                .expect("drain's task ended");
        }
    }

    /// The signals were counted when they were sent, and nobody else will handle them.
    #[tokio::test]
    async fn signals_left_in_a_dead_queue_do_not_keep_the_topology_active() {
        let (scheme, listener) = listening();
        let (sender, mut queue) = unbounded_channel();
        scheme.trigger(Sending { from: 0, copies: 2 });
        sender.send(Signal::new("Gone", "first")).unwrap();
        sender.send(Signal::new("Gone", "second")).unwrap();
        queue.close();

        listener.died(queue, false);
        finish(&scheme).await;

        assert_eq!(scheme.ledger.totals(), (2, 2));
    }

    /// A send that was past tokio's closed check when the listener died lands after the queue was
    /// handed over.
    #[tokio::test]
    async fn a_signal_that_lands_in_a_handed_over_queue_is_counted() {
        let (scheme, listener) = listening();
        // Left open: it stands in for a closed queue whose last send is still under way.
        let (sender, queue) = unbounded_channel();

        listener.died(queue, false);
        yield_now().await; // drain's task finds the queue empty and waits
        scheme.trigger(Sending { from: 0, copies: 1 });
        sender.send(Signal::new("Gone", "late")).unwrap();
        drop(sender);
        finish(&scheme).await;

        assert_eq!(scheme.ledger.totals(), (1, 1));
    }

    /// Delivery holds its senders for good, so only closing the queue can end the task.
    #[tokio::test]
    async fn drains_task_ends_while_a_sender_is_still_held() {
        let (scheme, listener) = listening();
        let (sender, mut queue) = unbounded_channel::<Signal>();
        queue.close();

        listener.died(queue, false);
        finish(&scheme).await;

        drop(sender);
    }

    /// Panics when it is dropped.
    struct Fuse;
    impl Drop for Fuse {
        fn drop(&mut self) {
            panic!("a parameter that panics when it is dropped");
        }
    }

    /// What is behind that signal is still counted, so the topology can still end.
    #[tokio::test]
    async fn a_parameter_that_panics_when_dropped_does_not_stop_the_drain() {
        let (scheme, listener) = listening();
        let (sender, mut queue) = unbounded_channel();
        scheme.trigger(Sending { from: 0, copies: 2 });
        sender
            .send(Signal::new("Gone", "first").with_param("fuse", Fuse))
            .unwrap();
        sender.send(Signal::new("Gone", "second")).unwrap();
        queue.close();

        listener.died(queue, false);
        finish(&scheme).await;

        assert_eq!(scheme.ledger.totals(), (2, 2));
    }

    /// Emits when it is dropped.
    struct Emits(Link);
    impl Drop for Emits {
        fn drop(&mut self) {
            self.0.emitted(Signal::new("Gate", "dropped"));
        }
    }

    /// The topology is stopping, so counting the signal first would close the topology, and what
    /// its parameter emits would be refused.
    #[tokio::test]
    async fn what_a_dropped_parameter_emits_still_goes_out() {
        let (scheme, listener) = listening();
        let (live, mut heard) = unbounded_channel();
        scheme.delivery.wire(vec![vec![], vec![live]]);
        let (sender, mut queue) = unbounded_channel();
        scheme.trigger(Sending { from: 0, copies: 1 });
        sender
            .send(Signal::new("Gone", "last").with_param("emits", Emits(listener.clone())))
            .unwrap();
        queue.close();

        Link::new(&scheme, 0).stop_asked();
        listener.died(queue, false);
        finish(&scheme).await;

        assert_eq!(heard.try_recv().unwrap().route, "dropped");
    }
}
