//! A handler that panics does not keep the topology from shutting down.
//!
//! The component dies, as it always has, but the signal it was handling and everything queued
//! behind it must still count as handled, or the topology never falls silent.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use objectspell::Connector;

type Log = Arc<Mutex<Vec<String>>>;

#[objectspell::emitter]
pub trait Producer {
    async fn boom();
    async fn done();
}

#[objectspell::state]
pub struct Producer {}

#[objectspell::receiver]
impl Connector for Producer {
    async fn connected(&self) {
        self.boom().await;
        self.done().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

/// Panics on `boom`, with `done` queued behind it.
#[objectspell::state]
pub struct Fragile {}

#[objectspell::receiver]
impl Producer for Fragile {
    async fn boom(&self) {
        panic!("Fragile could not take it");
    }

    async fn done(&self) {}
}

/// Still handles what it is sent, whatever happened to `Fragile`.
#[objectspell::state]
pub struct Bystander {
    pub log: Log,
}

#[objectspell::receiver]
impl Producer for Bystander {
    async fn boom(&self) {
        self.log.lock().unwrap().push("boom".to_string());
    }

    async fn done(&self) {
        self.log.lock().unwrap().push("done".to_string());
    }
}

#[objectspell::receiver]
impl Producer for Connector {
    async fn boom(&self) {}

    async fn done(&self) {
        self.disconnect().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_panicking_handler_does_not_keep_connect_from_returning() {
    let log = Log::default();

    // A deadlock guard, not a wait: without the fix this never returns.
    tokio::time::timeout(
        Duration::from_secs(10),
        Connector::new().connect((
            Producer::default(),
            Fragile::default(),
            Bystander::init(log.clone()),
        )),
    )
    .await
    .expect("the topology shut down on its own")
    .expect("the topology wiring is valid");

    assert_eq!(*log.lock().unwrap(), ["boom", "done"]);
}
