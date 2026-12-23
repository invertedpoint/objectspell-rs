//! Components written by hand, without the `state` macro, as a library built on objectspell
//! writes them.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use objectspell::connector::Connectable;
use objectspell::{
    AnyState, Connector, EmitterCore, Facts, Link, ListenerHandle, Signal, SignalDispatcher,
    StateCore,
};
use tokio::sync::mpsc::UnboundedSender;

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

/// Only sends. It shares its emitter, so that code of its own can send from anywhere.
struct Knocker {
    facts: Facts,
    emitter: Arc<EmitterCore>,
    /// Knocks as soon as it has its link.
    hasty: bool,
}

impl Knocker {
    fn new() -> Self {
        let mut facts = Facts::new("Knocker");
        facts.routes = vec!["knocked"];
        Self {
            facts,
            emitter: Arc::new(EmitterCore::new("Knocker")),
            hasty: false,
        }
    }
}

fn knock(emitter: &EmitterCore) {
    emitter.broadcast(Signal::new("Knocker", "knocked"));
}

impl AnyState for Knocker {
    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn queue(&self) -> Option<UnboundedSender<Signal>> {
        None
    }

    fn take_link(&self, link: Link) {
        self.emitter.link_slot().set(link);
        if self.hasty {
            knock(&self.emitter);
        }
    }

    fn start_listener(&self, _link: Link) -> Option<ListenerHandle> {
        None
    }
}

impl Connectable for Knocker {
    fn into_states(self, vec: &mut Vec<Box<dyn AnyState>>) {
        vec.push(Box::new(self));
    }
}

#[objectspell::receiver]
impl Knocker for Connector {
    async fn knocked(&self) {
        self.disconnect().await;
    }
}

#[objectspell::state]
pub struct Door {
    pub log: Log,
}

#[objectspell::receiver]
impl Connector for Door {
    async fn connected(&self) {
        self.log.lock().unwrap().push("connected".to_string());
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}

#[objectspell::receiver]
impl Knocker for Door {
    async fn knocked(&self) {
        self.log.lock().unwrap().push("knocked".to_string());
    }
}

/// Listens with a core and a dispatcher of its own, and sends nothing of its own.
struct Ear {
    facts: Facts,
    core: Mutex<StateCore>,
    /// An emitter it knocks on as its listener is started.
    starting: Option<Arc<EmitterCore>>,
}

struct Hearing {
    log: Log,
}

#[objectspell::async_trait]
impl SignalDispatcher for Hearing {
    fn channel(&self) -> &'static str {
        "Knocker"
    }

    fn route(&self) -> &'static str {
        "knocked"
    }

    async fn dispatch(&self, _signal: &Signal) {
        self.log.lock().unwrap().push("heard".to_string());
    }
}

impl Ear {
    fn new(log: Log) -> Self {
        let mut core = StateCore::new();
        core.register(Box::new(Hearing { log }));
        let mut facts = Facts::new("Ear");
        facts.declared = core.registered();
        core.install_connector_receiver();
        facts.channels = core.registered().into_keys().collect();
        Self {
            facts,
            core: Mutex::new(core),
            starting: None,
        }
    }

    fn core(&self) -> std::sync::MutexGuard<'_, StateCore> {
        self.core.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AnyState for Ear {
    fn facts(&self) -> &Facts {
        &self.facts
    }

    fn queue(&self) -> Option<UnboundedSender<Signal>> {
        Some(self.core().sender())
    }

    fn take_link(&self, _link: Link) {}

    fn start_listener(&self, link: Link) -> Option<ListenerHandle> {
        if let Some(emitter) = &self.starting {
            knock(emitter);
        }
        self.core().spawn_listener(link)
    }
}

impl Connectable for Ear {
    fn into_states(self, vec: &mut Vec<Box<dyn AnyState>>) {
        vec.push(Box::new(self));
    }
}

/// Puts its component before the ones collected so far.
struct InFront(Ear);

impl Connectable for InFront {
    fn into_states(self, vec: &mut Vec<Box<dyn AnyState>>) {
        vec.insert(0, Box::new(self.0));
    }
}

/// Knock once `Door` has heard `connected`, which is once the topology is running.
fn knock_once_running(emitter: Arc<EmitterCore>, door: Log) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        tokio::time::timeout(Duration::from_secs(10), async {
            while entries(&door).is_empty() {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .expect("Door heard connected");
        knock(&emitter);
    })
}

#[tokio::test]
async fn a_shared_emitter_reaches_the_topology_only_while_it_runs() {
    let knocker = Knocker::new();
    let emitter = Arc::clone(&knocker.emitter);
    let door = log();

    knock(&emitter);
    let knocking = knock_once_running(Arc::clone(&emitter), door.clone());
    run(Connector::new().connect((knocker, Door::init(door.clone())))).await;
    knocking.await.unwrap();
    // `Door`'s listener has ended by now, so this knock can only fail the test by panicking. That
    // it is refused is pinned by the unit tests in `points/delivery.rs`.
    knock(&emitter);

    assert_eq!(entries(&door), ["connected", "knocked"]);
}

#[tokio::test]
async fn a_component_with_its_own_core_listens_and_stops() {
    let knocker = Knocker::new();
    let emitter = Arc::clone(&knocker.emitter);
    let (door, ear) = (log(), log());

    let knocking = knock_once_running(emitter, door.clone());
    run(Connector::new().connect((knocker, Door::init(door), Ear::new(ear.clone())))).await;
    knocking.await.unwrap();

    assert_eq!(entries(&ear), ["heard"]);
}

/// A component with code of its own may emit the moment it has its link.
#[tokio::test]
async fn connected_comes_before_what_a_component_emits_on_being_linked() {
    let knocker = Knocker {
        hasty: true,
        ..Knocker::new()
    };
    let door = log();

    run(Connector::new().connect((knocker, Door::init(door.clone())))).await;

    assert_eq!(entries(&door), ["connected", "knocked"]);
}

/// The first listener to start may emit through a component further on, whose emitter is shared.
#[tokio::test]
async fn every_component_is_linked_before_the_first_listener_starts() {
    let knocker = Knocker::new();
    let (door, ear) = (log(), log());
    let early = Ear {
        starting: Some(Arc::clone(&knocker.emitter)),
        ..Ear::new(ear.clone())
    };

    // `early` comes before `knocker`, so in a single loop its listener would start before `knocker`
    // has its link.
    run(Connector::new().connect((early, knocker, Door::init(door.clone())))).await;

    assert_eq!(entries(&door), ["connected", "knocked"]);
    assert_eq!(entries(&ear), ["heard"]);
}

#[tokio::test]
async fn a_connectable_may_put_its_component_in_front() {
    let knocker = Knocker::new();
    let emitter = Arc::clone(&knocker.emitter);
    let (door, ear) = (log(), log());

    let knocking = knock_once_running(emitter, door.clone());
    run(Connector::new().connect((knocker, Door::init(door), InFront(Ear::new(ear.clone())))))
        .await;
    knocking.await.unwrap();

    assert_eq!(entries(&ear), ["heard"]);
}
