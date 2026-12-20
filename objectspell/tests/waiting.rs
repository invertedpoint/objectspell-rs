//! What `connect()` waits for: the listeners, and, if there are any, the close.
//!
//! These pin what 0.2.0 does, so that the rebuilt internals can be held to it.
//!
//! The `Connector` receives nothing here, so no topology in this file has to carry a particular
//! component, and nothing but the timeout ends a topology that has listeners.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use objectspell::Connector;

/// Listens to nothing, so it has no listener for `connect()` to wait for.
#[objectspell::state]
pub struct Idle {}

/// Dies on `connected`, and takes its only listener with it.
#[objectspell::state]
pub struct Mortal {
    pub died: Arc<AtomicBool>,
}

#[objectspell::receiver]
impl Connector for Mortal {
    async fn connected(&self) {
        self.died.store(true, Ordering::SeqCst);
        panic!("Mortal could not take it");
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[tokio::test]
async fn a_topology_with_no_listener_returns_at_once() {
    let outcome = tokio::time::timeout(
        Duration::from_secs(10),
        Connector::new().connect((Idle::default(),)),
    )
    .await;

    assert!(matches!(outcome, Ok(Ok(()))));
}

#[tokio::test]
async fn a_topology_whose_listeners_have_all_died_still_waits_for_disconnect() {
    let died = Arc::new(AtomicBool::new(false));

    let outcome = tokio::time::timeout(
        Duration::from_millis(300),
        Connector::new().connect((Mortal::init(died.clone()),)),
    )
    .await;

    assert!(
        died.load(Ordering::SeqCst),
        "Mortal's listener ran and died"
    );
    assert!(
        outcome.is_err(),
        "connect() went on waiting, though nobody had called disconnect()"
    );
}

/// `connect()` is spawned by users, so its future has to be `Send`. This only has to compile.
#[test]
fn a_connect_can_be_spawned() {
    fn assert_send<T: Send>(_: T) {}

    assert_send(Connector::new().connect((Idle::default(),)));
}
