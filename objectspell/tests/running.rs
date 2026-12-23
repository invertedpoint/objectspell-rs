//! Running a topology: when components start, how long they live, and what a dropped `connect()`
//! leaves behind.
//!
//! These pin what 0.2.0 does, so that the rebuilt internals can be held to it.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Weak};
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

/// Holds back `started` until the test lets it go, so that every other component is listening
/// before the topology starts to shut down.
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

/// Three components that log the same three things, each to a log of its own.
macro_rules! logging_component {
    ($name:ident) => {
        #[objectspell::state]
        pub struct $name {
            pub log: Log,
        }

        #[objectspell::receiver]
        impl Connector for $name {
            async fn connected(&self) {
                self.log.lock().unwrap().push("connected".to_string());
            }

            async fn disconnecting(&self) {}

            async fn disconnected(&self) {
                self.log.lock().unwrap().push("disconnected".to_string());
            }
        }

        #[objectspell::receiver]
        impl Starter for $name {
            async fn started(&self) {
                self.log.lock().unwrap().push("started".to_string());
            }
        }
    };
}

logging_component!(First);
logging_component!(Second);
logging_component!(Third);

/// Only holds a resource, and listens to nothing: it has no listener of its own to keep it alive.
#[objectspell::state]
pub struct Holder {
    pub _resource: Arc<()>,
}

/// Looks at the resource `Holder` keeps, when the topology is closing.
#[objectspell::state]
pub struct Seeker {
    pub resource: Weak<()>,
    pub log: Log,
}

#[objectspell::receiver]
impl Connector for Seeker {
    async fn connected(&self) {}

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {
        let alive = self.resource.upgrade().is_some();
        self.log.lock().unwrap().push(format!("alive: {alive}"));
    }
}

#[objectspell::emitter]
pub trait Ping {
    async fn ping();
}

#[objectspell::state]
pub struct Ping {
    pub rounds: Arc<AtomicUsize>,
}

#[objectspell::emitter]
pub trait Pong {
    async fn pong();
}

#[objectspell::state]
pub struct Pong {}

#[objectspell::receiver]
impl Connector for Ping {
    async fn connected(&self) {
        self.ping().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Ping for Pong {
    async fn ping(&self) {
        self.pong().await;
    }
}

#[objectspell::receiver]
impl Pong for Ping {
    async fn pong(&self) {
        self.rounds.fetch_add(1, Ordering::SeqCst);
        tokio::time::sleep(Duration::from_millis(1)).await;
        self.ping().await;
    }
}

/// `Starter` comes first, so that the sends of `connected` to the three others are still to come
/// when it answers on another worker. A component that is sent `connected` only after `started`
/// could already be in flight would lose that race, and it is run many times because the race is
/// short.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_components_first_signal_is_connected() {
    for _ in 0..200 {
        let go = Arc::new(Notify::new());
        let (first, second, third) = (log(), log(), log());

        go.notify_one();
        run(Connector::new().connect((
            Starter::init(go),
            First::init(first.clone()),
            Second::init(second.clone()),
            Third::init(third.clone()),
        )))
        .await;

        for log in [&first, &second, &third] {
            assert_eq!(entries(log), ["connected", "started", "disconnected"]);
        }
    }
}

#[tokio::test]
async fn a_component_lives_until_connect_returns() {
    let go = Arc::new(Notify::new());
    let resource = Arc::new(());
    let weak = Arc::downgrade(&resource);
    let seen = log();

    go.notify_one();
    run(Connector::new().connect((
        Starter::init(go),
        Holder::init(resource),
        Seeker::init(weak.clone(), seen.clone()),
    )))
    .await;

    assert_eq!(entries(&seen), ["alive: true"]);
    assert!(weak.upgrade().is_none());
}

#[tokio::test]
async fn dropping_connect_leaves_the_components_running() {
    // `go` is never notified, so nothing ends this topology: the timeout has to expire, and
    // dropping the `connect()` future is all that happens to it.
    let go = Arc::new(Notify::new());
    let rounds = Arc::new(AtomicUsize::new(0));

    let outcome = tokio::time::timeout(
        Duration::from_millis(50),
        Connector::new().connect((
            Starter::init(go),
            Ping::init(rounds.clone()),
            Pong::default(),
        )),
    )
    .await;
    assert!(outcome.is_err(), "nothing ended the topology");

    let at_the_drop = rounds.load(Ordering::SeqCst);
    tokio::time::timeout(Duration::from_secs(10), async {
        while rounds.load(Ordering::SeqCst) < at_the_drop + 5 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .expect("Ping and Pong kept going after connect() was dropped");
}

/// With `connect()` gone, whoever finds the silence still sends `disconnected`.
///
/// This one is new behaviour: in 0.2.0 only a running `connect()` could send `disconnected`.
#[tokio::test]
async fn a_dropped_connect_still_ends_with_disconnected() {
    let go = Arc::new(Notify::new());
    let seen = log();

    let outcome = tokio::time::timeout(
        Duration::from_millis(50),
        Connector::new().connect((Starter::init(go.clone()), First::init(seen.clone()))),
    )
    .await;
    assert!(outcome.is_err(), "nothing ended the topology yet");

    go.notify_one();
    let ended = tokio::time::timeout(Duration::from_secs(10), async {
        while entries(&seen).len() < 3 {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await;

    assert!(ended.is_ok(), "First heard only {:?}", entries(&seen));
    assert_eq!(entries(&seen), ["connected", "started", "disconnected"]);
}
