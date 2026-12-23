//! The engine's points, one module each, and for tests a scheme that only records.
//!
//! The rules a topology is checked against are in `validation`, the sending of each signal to its
//! queues in `delivery`, the Connector's own signals in `lifecycle`, the count of signals and the
//! announcement of silence in `ledger`, the move from running to closed in `phase`, the emptying
//! of a dead listener's queue in `drain`, and the lines on stderr in `report`.

pub(crate) mod delivery;
pub(crate) mod drain;
pub(crate) mod ledger;
pub(crate) mod lifecycle;
pub(crate) mod phase;
pub(crate) mod report;
pub(crate) mod validation;

#[cfg(test)]
pub(crate) use recorder::Recorder;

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
            self.write(&format!(
                "emitted {} {}.{}",
                moment.from, moment.signal.channel, moment.signal.route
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
