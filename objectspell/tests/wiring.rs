//! Registration: what a component declares, and what it is given.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position.

use std::collections::{BTreeMap, BTreeSet};

use objectspell::Topology;

#[objectspell::emitter]
pub trait Pinger {
    async fn ping(value: String);
}

#[objectspell::state]
pub struct Pinger {}

#[objectspell::state]
pub struct Ponger {}

#[objectspell::receiver]
impl Pinger for Ponger {
    async fn ping(&self, value: String) {
        let _ = value;
    }
}

#[test]
fn a_receiver_declared_in_a_test_binary_is_registered() {
    let ponger = Ponger::default().into_state();

    // `Connector` is the built-in receiver every listening component is given, so that one
    // `disconnected` signal can stop it.
    assert_eq!(
        ponger.facts().channels,
        BTreeSet::from(["Connector".into(), "Pinger".into()])
    );
}

#[tokio::test]
async fn a_component_that_listens_to_nothing_gets_no_listener() {
    let pinger = Pinger::default().into_state();

    assert!(pinger.facts().channels.is_empty());
    assert!(pinger.start_listener(&Topology::new()).await.is_none());
}

#[test]
fn a_component_reports_the_routes_it_declares() {
    let pinger = Pinger::default().into_state();

    assert_eq!(pinger.facts().name, "Pinger");
    assert_eq!(pinger.facts().routes, ["ping"]);
}

#[test]
fn a_component_with_no_emitter_block_declares_no_routes() {
    let ponger = Ponger::default().into_state();
    assert!(ponger.facts().routes.is_empty());
}

#[test]
fn declared_routes_exclude_the_built_in_connector_receiver() {
    let ponger = Ponger::default().into_state();

    // `channels` sees the injected built-in; `declared` must not.
    let written = BTreeMap::from([("Pinger".to_string(), BTreeSet::from(["ping".to_string()]))]);
    assert_eq!(ponger.facts().declared, written);
}
