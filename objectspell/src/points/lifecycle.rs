//! Lifecycle: the Connector's own signals, `connected`, `disconnecting` and `disconnected`.

use crate::moments::{Accepted, Closed, Emitted, Stopping, CONNECTOR};
use crate::omicron::{On, Trigger};
use crate::signal::Signal;

/// Emits `Connector.connected` when the topology starts, `Connector.disconnecting` when it starts
/// to stop, and `Connector.disconnected` when it has closed.
pub(crate) struct Lifecycle;

impl Lifecycle {
    fn emit<S: Trigger<Emitted>>(scheme: &S, route: &str) {
        scheme.trigger(Emitted {
            from: CONNECTOR,
            signal: Signal::new("Connector", route),
        });
    }
}

impl<S: Trigger<Emitted>> On<Accepted<'_>, S> for Lifecycle {
    fn on(&self, _moment: &Accepted<'_>, scheme: &S) {
        Self::emit(scheme, "connected");
    }
}

impl<S: Trigger<Emitted>> On<Stopping, S> for Lifecycle {
    fn on(&self, _moment: &Stopping, scheme: &S) {
        Self::emit(scheme, "disconnecting");
    }
}

impl<S: Trigger<Emitted>> On<Closed, S> for Lifecycle {
    fn on(&self, _moment: &Closed, scheme: &S) {
        Self::emit(scheme, "disconnected");
    }
}

#[cfg(test)]
mod tests {
    use super::Lifecycle;
    use crate::moments::{Accepted, Closed, Stopping};
    use crate::omicron::On;
    use crate::points::Recorder;

    #[test]
    fn starting_sends_connected() {
        let scheme = Recorder::default();
        Lifecycle.on(
            &Accepted {
                components: &[],
                links: Vec::new(),
            },
            &scheme,
        );
        assert_eq!(scheme.taken(), ["emitted 0 Connector.connected"]);
    }

    #[test]
    fn stopping_sends_disconnecting_and_closing_sends_disconnected() {
        let scheme = Recorder::default();
        Lifecycle.on(&Stopping, &scheme);
        Lifecycle.on(&Closed, &scheme);
        assert_eq!(
            scheme.taken(),
            [
                "emitted 0 Connector.disconnecting",
                "emitted 0 Connector.disconnected"
            ]
        );
    }
}
