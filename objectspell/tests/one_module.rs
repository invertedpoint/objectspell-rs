//! Module layout: a component and all its receivers, side by side in one module.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use objectspell::Connector;

/// What a component recorded. Held behind an `Arc` because `connect()` consumes the components,
/// so a test can only read back through something it kept a handle to.
type Log = Arc<Mutex<Vec<String>>>;

/// Run a topology to completion. The timeout is a deadlock guard, not a wait: every topology
/// here shuts down in milliseconds.
async fn run(topology: impl std::future::Future<Output = Result<(), objectspell::WiringError>>) {
    tokio::time::timeout(Duration::from_secs(10), topology)
        .await
        .expect("the topology shut down on its own")
        .expect("the topology wiring is valid");
}

/// Has a signal called `connected`, as the Connector does.
#[objectspell::emitter]
pub trait Socket {
    async fn connected(peer: String);
}

#[objectspell::state]
pub struct Socket {}

#[objectspell::receiver]
impl Connector for Socket {
    async fn connected(&self) {
        // This sends the Socket's signal. It does not call the handler it is in.
        self.connected("Ada".to_string()).await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Socket for Connector {
    async fn connected(&self, _peer: String) {
        self.disconnect().await;
    }
}

/// Hears a `connected` on each of its two channels.
#[objectspell::state]
pub struct Chat {
    pub log: Log,
}

#[objectspell::receiver]
impl Connector for Chat {
    async fn connected(&self) {
        self.log.lock().unwrap().push("Connector".to_string());
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Socket for Chat {
    async fn connected(&self, peer: String) {
        self.log.lock().unwrap().push(format!("Socket: {peer}"));
    }
}

#[tokio::test]
async fn two_receivers_of_a_component_can_share_a_signal_name() {
    let log = Log::default();

    run(Connector::new().connect((Socket::default(), Chat::init(log.clone())))).await;

    // The Connector's `connected` is first in every queue, so the order is certain.
    assert_eq!(*log.lock().unwrap(), ["Connector", "Socket: Ada"]);
}
