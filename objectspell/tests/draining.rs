//! Draining: what is in progress when `disconnect()` is called is finished, and what the
//! `disconnecting` handlers emit is handled.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. One topology serves every
//! test in this file, and runs once, on the first test that asks for its outcome.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use objectspell::Connector;

type Log = Arc<Mutex<Vec<String>>>;

#[objectspell::emitter]
pub trait Producer {
    async fn item(value: String);
    async fn done();
}

#[objectspell::state]
pub struct Producer {}

#[objectspell::receiver]
impl Connector for Producer {
    async fn connected(&self) {
        for value in 0..5 {
            self.item(value.to_string()).await;
        }
        self.done().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::emitter]
pub trait Refiner {
    async fn refined(value: String);
}

/// Slow: still working through the items when `disconnect()` is called.
#[objectspell::state]
pub struct Refiner {}

#[objectspell::receiver]
impl Producer for Refiner {
    async fn item(&self, value: String) {
        tokio::time::sleep(Duration::from_millis(10)).await;
        self.refined(value).await;
    }

    async fn done(&self) {}
}

#[objectspell::state]
pub struct Store {
    pub log: Log,
}

#[objectspell::receiver]
impl Refiner for Store {
    async fn refined(&self, value: String) {
        self.log.lock().unwrap().push(format!("refined {value}"));
    }
}

#[objectspell::receiver]
impl Closer for Store {
    async fn goodbye(&self) {
        self.log.lock().unwrap().push("goodbye".to_string());
    }
}

#[objectspell::emitter]
pub trait Closer {
    async fn goodbye();
}

#[objectspell::state]
pub struct Closer {
    pub disconnecting_count: Arc<AtomicUsize>,
}

#[objectspell::receiver]
impl Connector for Closer {
    async fn connected(&self) {}

    async fn disconnecting(&self) {
        self.disconnecting_count.fetch_add(1, Ordering::SeqCst);
        self.goodbye().await;
    }

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Producer for Connector {
    async fn item(&self, _value: String) {}

    async fn done(&self) {
        // Twice: the second call must do nothing.
        self.disconnect().await;
        self.disconnect().await;
    }
}

struct Outcome {
    store: Vec<String>,
    disconnecting_count: usize,
}

fn outcome() -> &'static Outcome {
    static OUTCOME: OnceLock<Outcome> = OnceLock::new();

    OUTCOME.get_or_init(|| {
        let log = Log::default();
        let count = Arc::new(AtomicUsize::new(0));

        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();

        // A deadlock guard, not a wait: a topology that hangs is a failure of its own.
        runtime.block_on(async {
            tokio::time::timeout(
                Duration::from_secs(10),
                Connector::new().connect((
                    Producer::default(),
                    Refiner::default(),
                    Store::init(log.clone()),
                    Closer::init(count.clone()),
                )),
            )
            .await
            .expect("the topology shut down on its own")
            .expect("the topology wiring is valid");
        });

        let store = log.lock().unwrap().clone();
        Outcome {
            store,
            disconnecting_count: count.load(Ordering::SeqCst),
        }
    })
}

#[test]
fn work_in_progress_at_disconnect_is_finished() {
    let store = &outcome().store;

    for value in 0..5 {
        assert!(
            store.contains(&format!("refined {value}")),
            "Store has {store:?}"
        );
    }
}

#[test]
fn what_disconnecting_handlers_emit_is_handled() {
    let store = &outcome().store;
    assert!(
        store.contains(&"goodbye".to_string()),
        "Store has {store:?}"
    );
}

#[test]
fn disconnecting_comes_once() {
    assert_eq!(outcome().disconnecting_count, 1);
}
