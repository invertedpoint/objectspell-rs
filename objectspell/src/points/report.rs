//! Report: the library's lines on stderr.

use crate::moments::{Missing, Refused, Unrouted};
use crate::omicron::On;
use crate::signal::Signal;

/// Prints a line to stderr for each signal that was refused or that nobody could handle.
pub(crate) struct Report;

impl<S> On<Refused<'_>, S> for Report {
    fn on(&self, moment: &Refused<'_>, _scheme: &S) {
        eprintln!("{}", refusal(moment.signal));
    }
}

impl<S> On<Unrouted<'_>, S> for Report {
    fn on(&self, moment: &Unrouted<'_>, _scheme: &S) {
        eprintln!("{}", unrouted(moment.signal, moment.missing));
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

/// The line printed when a signal reached a listener that lacked what it needed.
pub(crate) fn unrouted(signal: &Signal, missing: Missing) -> String {
    match missing {
        Missing::Channel => format!("No receiver found for channel: {}", signal.channel),
        Missing::Route => format!("No handler found for {}.{}", signal.channel, signal.route),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_refusal_line_names_the_signals_channel_and_route() {
        assert_eq!(
            refusal(&Signal::new("Closer", "goodbye")),
            "Closer.goodbye was emitted after disconnected and was not delivered"
        );
    }

    #[test]
    fn an_unrouted_line_says_what_was_missing() {
        assert_eq!(
            unrouted(&Signal::new("Nobody", "spoke"), Missing::Channel),
            "No receiver found for channel: Nobody"
        );
        assert_eq!(
            unrouted(&Signal::new("Talker", "mumbled"), Missing::Route),
            "No handler found for Talker.mumbled"
        );
    }
}
