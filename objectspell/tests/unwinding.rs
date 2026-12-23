//! A topology that unwinds: a handler panics while it closes, or the user's own test fails while
//! it runs.
//!
//! These pin what 0.2.0 does, so that the rebuilt internals can be held to it.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use objectspell::Connector;
use tokio::sync::Notify;

/// What a component recorded. Held behind an `Arc` because `connect()` consumes the components,
/// so a test can only read back through something it kept a handle to.
type Log = Arc<Mutex<Vec<String>>>;

fn log() -> Log {
    Arc::new(Mutex::new(Vec::new()))
}

fn entries(log: &Log) -> Vec<String> {
    log.lock().unwrap().clone()
}

/// Run a topology to completion. The timeout is a deadlock guard, not a wait: every topology
/// here shuts down in milliseconds, and one that hangs is exactly the failure being tested for.
async fn run(topology: impl std::future::Future<Output = Result<(), objectspell::WiringError>>) {
    tokio::time::timeout(Duration::from_secs(10), topology)
        .await
        .expect("the topology shut down on its own")
        .expect("the topology wiring is valid");
}

#[objectspell::emitter]
pub trait Starter {
    async fn started();
}

/// Ends the topology with `started`, once the test lets it go. If the test never does, nothing ends
/// the topology.
#[objectspell::state]
pub struct Starter {
    pub go: Arc<Notify>,
}

#[objectspell::receiver]
impl Connector for Starter {
    async fn connected(&self) {
        self.go.notified().await;
        self.started().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Starter for Connector {
    async fn started(&self) {
        self.disconnect().await;
    }
}

/// Hears all three `Connector` signals, whatever happens to the others.
#[objectspell::state]
pub struct Bystander {
    pub log: Log,
}

#[objectspell::receiver]
impl Connector for Bystander {
    async fn connected(&self) {
        self.log.lock().unwrap().push("connected".to_string());
    }

    async fn disconnecting(&self) {
        self.log.lock().unwrap().push("disconnecting".to_string());
    }

    async fn disconnected(&self) {
        self.log.lock().unwrap().push("disconnected".to_string());
    }
}

/// Panics in the `Connector` handler that `on` names, and logs that name just before. On
/// `disconnecting` it sleeps first, so that its panic is the last thing to happen while the
/// topology closes.
#[objectspell::state]
pub struct Fragile {
    pub on: &'static str,
    pub panicked: Log,
}

#[objectspell::receiver]
impl Connector for Fragile {
    async fn connected(&self) {}

    async fn disconnecting(&self) {
        if self.on == "disconnecting" {
            tokio::time::sleep(Duration::from_millis(50)).await;
            self.panicked.lock().unwrap().push(self.on.to_string());
            panic!("Fragile could not take it");
        }
    }

    async fn disconnected(&self) {
        if self.on == "disconnected" {
            self.panicked.lock().unwrap().push(self.on.to_string());
            panic!("Fragile could not take it");
        }
    }
}

/// Never gets past `connected`.
#[objectspell::state]
pub struct Stuck {}

#[objectspell::receiver]
impl Connector for Stuck {
    async fn connected(&self) {
        std::future::pending::<()>().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[tokio::test]
async fn a_handler_that_panics_last_on_disconnecting_does_not_stop_the_close() {
    let go = Arc::new(Notify::new());
    let (seen, panicked) = (log(), log());

    go.notify_one();
    run(Connector::new().connect((
        Starter::init(go),
        Fragile::init("disconnecting", panicked.clone()),
        Bystander::init(seen.clone()),
    )))
    .await;

    assert_eq!(entries(&panicked), ["disconnecting"]);
    assert_eq!(
        entries(&seen),
        ["connected", "disconnecting", "disconnected"]
    );
}

#[tokio::test]
async fn a_handler_that_panics_on_disconnected_does_not_keep_connect_from_returning() {
    let go = Arc::new(Notify::new());
    let (seen, panicked) = (log(), log());

    go.notify_one();
    run(Connector::new().connect((
        Starter::init(go),
        Fragile::init("disconnected", panicked.clone()),
        Bystander::init(seen.clone()),
    )))
    .await;

    assert_eq!(entries(&panicked), ["disconnected"]);
    assert_eq!(
        entries(&seen),
        ["connected", "disconnecting", "disconnected"]
    );
}

thread_local! {
    /// Panics raised on this thread since the test began, counted by the hook below.
    static PANICS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The runtime is dropped while this thread unwinds, and it drops every listener with it. Tokio
/// catches a panic raised while it drops a task, so a second one would not abort the process
/// here, but the user would see it on top of their own. So the test counts the panics on its own
/// thread, and wants exactly one: the user's.
#[test]
fn a_failed_assertion_while_a_topology_runs_is_reported_and_does_not_abort() {
    // The hook is global to the process, and the other tests here panic on threads of their own
    // at the same time, so each thread counts for itself. The previous hook still runs, so that
    // nothing is hidden.
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        PANICS.with(|count| count.set(count.get() + 1));
        previous(info);
    }));
    PANICS.with(|count| count.set(0));

    let outcome = std::panic::catch_unwind(|| {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        runtime.block_on(async {
            let seen = log();
            // `go` is never notified, so nothing ends this topology, and nobody awaits the task.
            tokio::spawn(Connector::new().connect((
                Starter::init(Arc::new(Notify::new())),
                Stuck::default(),
                Bystander::init(seen.clone()),
            )));

            tokio::time::timeout(Duration::from_secs(5), async {
                while !entries(&seen).contains(&"connected".to_string()) {
                    tokio::time::sleep(Duration::from_millis(1)).await;
                }
            })
            .await
            .expect("Bystander heard connected");
        });
        panic!("the user's own assertion");
    });
    let payload = outcome.unwrap_err();
    assert_eq!(
        payload.downcast_ref::<&str>(),
        Some(&"the user's own assertion")
    );
    assert_eq!(
        PANICS.with(|count| count.get()),
        1,
        "only the user's own panic was raised on this thread"
    );
}
