//! The engine's points, one module each, and for tests a scheme that only records.
//!
//! The rules a topology is checked against are in `validation`, the count of signals and the
//! announcement of silence in `ledger`, and the move from running to closed in `phase`.

pub(crate) mod ledger;
pub(crate) mod phase;
pub(crate) mod validation;

#[cfg(test)]
pub(crate) use recorder::Recorder;

#[cfg(test)]
mod recorder {
    use std::cell::RefCell;

    use crate::moments::{Closed, Quiet, Stopping};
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
}
