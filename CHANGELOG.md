# Changelog

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project
follows [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## 0.3.0 - 2026-12-26

The library's internals are built from events now, the way a program written with it is. Components
written with the macros need no change. Unless an entry says otherwise, what follows is for code
that implements `AnyState` or calls its methods, drives `EmitterCore` or `StateCore`, or names
`Topology`.

### Added

- **`objectspell::omicron`.** The small core that the internals are built on, for other libraries
  too: two traits, `On` and `Trigger`, and the rules that keep a design made of them sound.
- **`Facts`.** What the Connector needs to know about a component: its name, the signals it sends,
  the channels it listens to, and the receivers written for it.
- **`Link` and `LinkSlot`.** A component's handle on its topology, and the place where an emitter
  keeps it. `EmitterCore::link_slot()` returns that place, and a shared reference is enough to fill
  it.
- **`StateCore::registered()`.** What is registered so far: each channel with its routes.

### Changed

- **Signals cost less,** for everybody. The last listener of a signal gets the signal itself and not
  a copy, so a signal with one listener isn't copied at all. In our benchmark, passing a signal
  along a line of components takes about 20% less time than in 0.2.0, and sending one to eight
  listeners about 7% less. Starting a topology of ten components takes about 10% less.
- **`disconnected` handlers can run in another order,** for everybody. On a current-thread runtime,
  such as the one `#[tokio::test]` makes, and in browsers, 0.2.0 ran them in the order of the tuple.
  Now the component that handled the last signal before `disconnected` usually goes first, and the
  others follow in that order. No order between components was ever promised (see "Message order" in
  docs/lifecycle.md). If one cleanup has to come before another, do the second after `connect()` has
  returned. If the first doesn't have to wait for work in progress, it can move to `disconnecting`
  instead.
- **`AnyState` has four methods, none of them async,** in place of eight async ones:
  - `facts()` replaces `emitter_name`, `emitter_routes`, `channels` and `declared_routes`. It lends
    one `Facts`. Make it once with `Facts::new(name)`, set its fields `routes`, `channels` and
    `declared`, and keep it. A component that listens takes `declared` from
    `StateCore::registered()` before `install_connector_receiver()`, and the names in `channels`
    after it. Without `Connector` among them it never hears `disconnected`, and `connect()` waits
    forever.
  - `queue()` replaces `sender()`.
  - `take_link()` replaces `connect_receiver()`. It is called once, not once per listener. Give the
    link to the emitter with `link_slot().set(link)`, or nothing it sends goes out.
  - `start_listener()` takes a `Link` in place of a `&Topology`. It can't await, so keep the
    `StateCore` in a std `Mutex`, not a Tokio one.
  - `broadcast()` is gone: only the Connector needed it.
- **`StateCore::spawn_listener` takes a `Link`** in place of a `&Topology`.
- **An emitter stays with the first topology it is linked in.** In 0.2.0, an emitter with no
  listener in its first topology still worked in a second one.

### Removed

- **`Topology`.** A `Link` takes its place, but only `connect()` makes one. So an emitter or a
  listener can't be run outside a topology any more, not even in a test. Where a test called
  `Topology::new()`, connect a small topology instead.
- **`EmitterCore::connect`.** An emitter no longer holds the queues of its listeners. Give it a
  link, and the topology finds them.
- **`StateCore::channels` and `StateCore::declared_routes`.** `registered()` replaces both. Read it
  before `install_connector_receiver()` for what was written, and after it for everything.
- **The hidden field `state_core`** that `#[objectspell::state]` added to every component, and the
  hidden field `inner` of the wrapper it generates. The queue is made in `into_state()` now.

### Fixed

- **The components of a rejected topology are freed,** for everybody. In 0.2.0, one with a receiver
  written for it stayed in memory after `connect()` had returned a `WiringError`.
- **`disconnected` goes out even if the future of `connect()` was dropped,** for everybody. In 0.2.0
  only a running `connect()` could send it.
- **A signal's argument that panics when it is dropped no longer makes `connect()` panic,** for
  everybody. It happened if the signal was waiting in the queue of a component that had died.
- **What a signal's argument emits when it is dropped still goes out while the topology winds
  down,** for everybody. In 0.2.0 the signal was counted first, so the topology could close in
  between.
- **`connected` is the first signal in every queue** even if a component emits from a thread of its
  own while the topology starts. In 0.2.0 its signal could come first.
- **Two receivers of one component can share a module even if their channels share a signal name,**
  for everybody. In 0.2.0 that didn't compile: E0428 named a struct that the macro had made. It
  happened, for example, to a component that listens to the `Connector` and to a `Socket` with a
  `connected` of its own.
- **The README's links work on crates.io,** and the library's name is written `objectspell`
  everywhere.

## 0.2.0 - 2026-12-03

### Added

- **The `serde` feature.** Every emitter also registers an encoder that turns one of its signals
  into a serialisable tuple of arguments (`objectspell::encoding`). Off by default. A signal
  with a parameter that is not `serde::Serialize` gets no encoder, and `serializable` says so.
- **`disconnecting`.** A third Connector signal, emitted by `disconnect()`. It stops nothing:
  every component stays connected and keeps handling signals. Use it to stop whatever brings work
  in from outside.
- **`Topology`.** An opaque handle to the shared state that tells when a topology has fallen
  silent.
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
