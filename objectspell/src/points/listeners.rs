//! Listeners: gives every component its link, then starts the listeners, and keeps them for
//! `connect()` to wait for.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::listener::ListenerHandle;
use crate::moments::Accepted;
use crate::omicron::On;

/// Links every component, then starts each listener with its component's link, and keeps the
/// handles.
pub(crate) struct Listeners {
    started: Mutex<Vec<ListenerHandle>>,
}

impl Listeners {
    /// No listener started yet.
    pub(crate) fn new() -> Self {
        Self {
            started: Mutex::new(Vec::new()),
        }
    }

    /// The listeners started so far, which are forgotten.
    pub(crate) fn take(&self) -> Vec<ListenerHandle> {
        std::mem::take(&mut *self.lock())
    }

    fn lock(&self) -> MutexGuard<'_, Vec<ListenerHandle>> {
        self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl<S> On<Accepted<'_>, S> for Listeners {
    fn on(&self, moment: &Accepted<'_>, _scheme: &S) {
        // A loop of its own: every component has its link before the first listener runs, because
        // a handler may emit through another component's shared emitter.
        for (component, link) in moment.components.iter().zip(&moment.links) {
            component.take_link(link.clone());
        }
        for (component, link) in moment.components.iter().zip(&moment.links) {
            // Started before the lock is taken: this is the component's code.
            if let Some(listener) = component.start_listener(link.clone()) {
                self.lock().push(listener);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::Listeners;
    use crate::link::Link;
    use crate::moments::Accepted;
    use crate::omicron::On;
    use crate::points::{Part, Recorder};
    use crate::scheme::Scheme;

    /// Listens to nothing: no receiver is written for it.
    #[objectspell::state]
    pub struct Mute {}

    #[tokio::test]
    async fn every_component_is_linked_and_only_those_that_listen_are_started() {
        let (hearing, deaf) = (Part::new("Ear", &["Gate"]), Part::new("Gate", &[]));
        let scheme = Arc::new(Scheme::new(2));
        let listeners = Listeners::new();

        listeners.on(
            &Accepted {
                components: &[&hearing, &deaf],
                links: vec![Link::new(&scheme, 0), Link::new(&scheme, 1)],
            },
            &Recorder::default(),
        );

        assert_eq!(listeners.take().len(), 1);
        assert_eq!(hearing.slot.get().map(Link::component), Some(0));
        assert_eq!(deaf.slot.get().map(Link::component), Some(1));
    }

    #[test]
    fn a_component_that_listens_to_nothing_gets_no_listener() {
        let mute = Mute::default().into_state();
        let scheme = Arc::new(Scheme::new(1));

        assert!(mute.start_listener(Link::new(&scheme, 0)).is_none());
    }
}
