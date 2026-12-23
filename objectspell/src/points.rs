//! The engine's points, one module each, and for tests a scheme that only records.
//!
//! The rules a topology is checked against are in `validation`, the sending of each signal to its
//! queues in `delivery`, the Connector's own signals in `lifecycle`, the linking of the components
//! and the starting of their listeners in `listeners`, the count of signals and the announcement of
//! silence in `ledger`, the move from running to closed in `phase`, the emptying of a dead
//! listener's queue in `drain`, and the lines on stderr in `report`.

pub(crate) mod delivery;
pub(crate) mod drain;
pub(crate) mod ledger;
pub(crate) mod lifecycle;
pub(crate) mod listeners;
pub(crate) mod phase;
pub(crate) mod report;
pub(crate) mod validation;

#[cfg(test)]
pub(crate) use part::Part;
#[cfg(test)]
pub(crate) use recorder::Recorder;

#[cfg(test)]
mod part {
    use tokio::sync::mpsc::{unbounded_channel, UnboundedSender};

    use crate::any_state::{AnyState, Facts};
    use crate::link::{Link, LinkSlot};
    use crate::listener::ListenerHandle;
    use crate::signal::Signal;

    /// Tests only: a component made by hand, for a point that is handed components.
    pub(crate) struct Part {
        facts: Facts,
        /// Kept so that a test can tell this component's queue from another's.
        pub(crate) sender: UnboundedSender<Signal>,
        /// Where the link it is given goes.
        pub(crate) slot: LinkSlot,
        /// Whether it has a listener to start: an empty task.
        listens: bool,
    }

    impl Part {
        /// A component that listens to the channels in `hears`, and if there are none, to nothing.
        pub(crate) fn new(name: &str, hears: &[&str]) -> Self {
            let mut facts = Facts::new(name);
            facts.channels = hears.iter().map(|channel| channel.to_string()).collect();
            Self {
                facts,
                sender: unbounded_channel().0,
                slot: LinkSlot::new(),
                listens: !hears.is_empty(),
            }
        }
    }

    impl AnyState for Part {
        fn facts(&self) -> &Facts {
            &self.facts
        }

        fn queue(&self) -> Option<UnboundedSender<Signal>> {
            Some(self.sender.clone())
        }

        fn take_link(&self, link: Link) {
            self.slot.set(link);
        }

        fn start_listener(&self, _link: Link) -> Option<ListenerHandle> {
            self.listens.then(|| ListenerHandle::spawn(async {}))
        }
    }
}

#[cfg(test)]
mod recorder {
    use std::cell::RefCell;

    use crate::moments::{Closed, Emitted, NotSent, Quiet, Refused, Sending, Sent, Stopping};
    use crate::omicron::Trigger;

    /// Tests only: a scheme with no points, which writes down what it is asked to trigger.
    #[derive(Default)]
    pub(crate) struct Recorder(RefCell<Vec<String>>);

    impl Recorder {
        /// The lines written so far, which are forgotten.
        pub(crate) fn taken(&self) -> Vec<String> {
            std::mem::take(&mut *self.0.borrow_mut())
        }

        fn write(&self, line: &str) {
            self.0.borrow_mut().push(line.to_string());
        }
    }

    impl Trigger<Quiet> for Recorder {
        fn trigger(&self, _moment: Quiet) {
            self.write("quiet");
        }
    }
    impl Trigger<Stopping> for Recorder {
        fn trigger(&self, _moment: Stopping) {
            self.write("stopping");
        }
    }
    impl Trigger<Closed> for Recorder {
        fn trigger(&self, _moment: Closed) {
            self.write("closed");
        }
    }
    impl Trigger<Emitted> for Recorder {
        fn trigger(&self, moment: Emitted) {
            let signal = moment.signal.take().expect("nobody has taken it yet");
            self.write(&format!(
                "emitted {} {}.{}",
                moment.from, signal.channel, signal.route
            ));
        }
    }
    impl Trigger<Sending> for Recorder {
        fn trigger(&self, moment: Sending) {
            self.write(&format!("sending {} from {}", moment.copies, moment.from));
        }
    }
    impl Trigger<Sent<'_>> for Recorder {
        fn trigger(&self, moment: Sent<'_>) {
            self.write(&format!(
                "sent {}.{}",
                moment.signal.channel, moment.signal.route
            ));
        }
    }
    impl Trigger<NotSent> for Recorder {
        fn trigger(&self, moment: NotSent) {
            self.write(&format!("not sent from {}", moment.from));
        }
    }
    impl Trigger<Refused<'_>> for Recorder {
        fn trigger(&self, moment: Refused<'_>) {
            self.write(&format!(
                "refused {}.{}",
                moment.signal.channel, moment.signal.route
            ));
        }
    }
}
