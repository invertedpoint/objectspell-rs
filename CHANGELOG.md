# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## Unreleased

### Added

- **The `serde` feature.** Every emitter also registers an encoder that turns one of its signals
  into a serialisable tuple of arguments (`objectspell::encoding`). Off by default. A signal
  with a parameter that is not `serde::Serialize` gets no encoder, and `serializable` says so.
- **`disconnecting`.** A third Connector signal, emitted by `disconnect()`. It stops nothing:
  every component stays connected and keeps handling signals. Use it to stop whatever brings work
  in from outside.
- **`Topology`.** An opaque handle to the shared state that tells when a topology has fallen
  silent. `AnyState` and `StateCore` take it where they once took nothing.
- **A line on stderr for each signal emitted after `disconnected`**, naming the signal. Such a
  signal is not delivered.
- **`ListenerHandle`.** A started listener: on Tokio, or in a browser (`wasm32-unknown-unknown`)
  on the browser's event loop. `finished()` resolves once it has ended, however it ended.

### Changed

- **Listeners run in browsers.** On `wasm32-unknown-unknown` a listener is spawned onto the
  browser's event loop rather than Tokio; on WASI it stays on Tokio. `AnyState::start_listener`
  and `StateCore::spawn_listener` now return `Option<ListenerHandle>` instead of
  `Option<JoinHandle<()>>`; code that implements `AnyState` or calls `spawn_listener` by hand must
  follow. Components written with the macros are unaffected.
- **Shutdown waits for silence.** `disconnect()` emits `disconnecting`. `connect()` emits
  `disconnected`, still the last signal, once nothing is queued and no handler is running, and
  returns once every `disconnected` handler has. There is no time limit.
- **A topology whose listeners have all died waits for `disconnect()`.** `connect()` now waits for
  it, as docs/lifecycle.md says, where 0.1.0 returned `Ok(())`.
- **Signatures.** `AnyState::start_listener` and `AnyState::connect_receiver` take a `&Topology`,
  and so do `EmitterCore::connect` and `StateCore::spawn_listener`. Code that implements
  `AnyState` or calls these by hand must follow. An `AnyState` must start its listener through
  `StateCore::spawn_listener`, the only listener that counts, and every signal it queues must come
  through a counted broadcast, never pushed through `sender()` directly.
- **A hand-written Connector receiver needs `disconnecting`**, next to `connected` and
  `disconnected`. It may do nothing.
- **The Connector's senders are crate-private.** Only `connect()` and `disconnect()` emit its
  signals.
- **tokio 1.38** is the minimum, up from 1.

### Fixed

- **The race in #2**, where a shutdown could split one broadcast so that some receivers heard it
  and others did not, and the same race at start-up.
- **Signals emitted while the topology winds down are no longer lost.** What handlers emit
  between `disconnect()` and `disconnected` is handled.

## 0.1.0 - 2026-09-15

First release.

### Added

- **The four pieces**: `#[objectspell::emitter]` declares what a component sends,
  `#[objectspell::state]` makes a struct a component, `#[objectspell::receiver]` declares what
  it listens to, and `Connector` starts and stops a topology.
- **Wiring by type name.** A receiver block reads `impl Sender for Listener` — no registries, no
  callback lists, and no component referring to another's types.
- **Connect-time validation.** `connect()` returns `Result<(), WiringError>` and checks the whole
  topology before linking or starting anything. It reports a receiver named after a component
  that is not connected, a receiver that misses one of its channel's signals, and two connected
  components sharing a name.
- **Graceful shutdown.** `Connector::disconnect()` emits `disconnected`; every listening
  component handles it, so one signal stops the topology and `connect()` returns. Signals queued
  before the shutdown are still handled, and a handler already running always finishes.
- **Typed signal arguments.** Arguments travel as values behind an `Arc`, matched by parameter
  name and read back by type. A mismatch between an emitter and a handler panics with a message
  naming the channel, the route, and the argument.
- **Handlers may take `&mut self`.** A component handles one signal at a time behind an exclusive
  lock, so its own fields need no lock of yours.

### Notes

- Requires Rust 1.82.
- Four dependencies: `objectspell-macros`, `tokio`, `async-trait`, `inventory`.
- Signal declarations take no visibility, the same as real trait methods, and the generated
  senders are public. Writing `pub` is still accepted.
