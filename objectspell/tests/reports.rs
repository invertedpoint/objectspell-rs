//! What a topology writes to stderr when a signal goes nowhere.
//!
//! These pin what 0.2.0 does, so that the rebuilt internals can be held to it. The test runs
//! itself again as a child process, because stderr belongs to the process, not to a test.
//!
//! Components are declared at module scope, not inside test functions: the `receiver` macro
//! expands to an `inventory` submission, which needs item position. Because those submissions
//! are shared by the whole test binary, every channel the `Connector` receives here must be
//! present in every topology in this file.

use std::process::Command;
use std::time::Duration;

use objectspell::{Connector, Signal};

#[objectspell::emitter]
pub trait Talker {
    async fn said();
}

/// Sends a signal to a channel nobody has, one that its channel does not declare, and, once the
/// topology is closed, one that can no longer be delivered.
#[objectspell::state]
pub struct Talker {}

#[objectspell::receiver]
impl Connector for Talker {
    async fn connected(&self) {
        self.emitter_core.broadcast(Signal::new("Nobody", "spoke"));
        self.emitter_core
            .broadcast(Signal::new("Talker", "mumbled"));
        self.said().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {
        self.said().await;
    }
}

/// Only the `Connector` listens to `Talker`, so each line is written once and in this order.
#[objectspell::receiver]
impl Talker for Connector {
    async fn said(&self) {
        self.disconnect().await;
    }
}

#[objectspell::emitter]
pub trait Loner {
    async fn alone();
}

/// Emits a signal that nobody listens to, which is not a mistake and writes nothing.
#[objectspell::state]
pub struct Loner {}

#[objectspell::receiver]
impl Connector for Loner {
    async fn connected(&self) {}

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {
        self.alone().await;
    }
}

/// The topology that writes the lines, run to its end on a runtime of its own.
fn talk() {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            tokio::time::timeout(
                Duration::from_secs(10),
                Connector::new().connect((Talker::default(), Loner::default())),
            )
            .await
            .expect("the topology shut down on its own")
            .expect("the topology wiring is valid");
        });
}

#[test]
fn what_goes_to_stderr_reads_as_it_always_has() {
    if std::env::var_os("OBJECTSPELL_TALK").is_some() {
        return talk();
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "what_goes_to_stderr_reads_as_it_always_has",
            "--nocapture",
        ])
        .env("OBJECTSPELL_TALK", "1")
        .output()
        .unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(
        output.status.success(),
        "the two unrouted signals were counted, so it ended. Its stderr:\n{stderr}"
    );
    assert_eq!(
        stderr.lines().collect::<Vec<_>>(),
        [
            "No receiver found for channel: Nobody",
            "No handler found for Talker.mumbled",
            "Talker.said was emitted after disconnected and was not delivered",
        ]
    );
}
