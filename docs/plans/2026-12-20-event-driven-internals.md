# Event-Driven Internals (objectspell 0.3.0) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

## Context

objectspell lets components talk in signals without knowing each other. Its own code isn't built
that way: `connect()` does five jobs in seven steps, and counting for silence is spread over four
files. Each planned feature would add a step there and a flag somewhere else. The approved proposal
rebuilds the inside the way components already work: small parts, each with one job, that pass each
other notes.

**When this is done:**

- Code written with the macros needs no change. It behaves as it does in 0.2.0, apart from the two
  fixes listed under "What this plan adds to the spec". Tests show both.
- Each internal job can be read in one place, and so can the order that makes shutdown correct.
- The small core is public as `objectspell::omicron`, and has been tried on portalcraft-rs.
- The branch is measured, documented, and ready to release as 0.3.0.

**The order of the work:** pin what 0.2.0 does with tests (Task 1). Build the new parts beside the
old engine, each tested alone (Tasks 2 to 6). Switch over in one commit and delete the old engine
(Task 7). Measure it (Task 8), try the core on portalcraft-rs (Task 9), write it up (Task 10).

**Goal:** Rebuild the library's internals as eight points on a small public core,
`objectspell::omicron`, with nothing to change in code written with the macros.

**Architecture:** A *point* has one job and reacts to *moments* (`On<M, S>`). The private struct
`Scheme` holds every point and, in one file, the ordered list of who reacts to each moment
(`Trigger<M>`). A component's emitter and listener reach the scheme through a narrow handle, `Link`.
Every call is static and synchronous.

**Tech Stack:** Rust (edition 2021, 1.82 and stable), tokio 1.38+ (`rt`, `sync`), async-trait,
inventory. Measured with `objectspell-bench`, an unpublished harness in a folder beside this
repository.

**Spec:** `docs/proposals/event-driven-internals.md`. Read both; this plan names the spec's sections
instead of repeating them.

## How it runs

Subagent-driven development. A fresh Sonnet subagent implements each task, fix rounds included (Opus
from the fourth round on). An Opus reviewer at max effort checks each task before the next one
starts, and one Opus review of the whole branch closes the run. The main session does Tasks 8 and 9
itself, because they need this machine and a second repository. The work stays on the branch
`event-driven-internals`. The maintainer pushes, opens the pull request, tags and releases.

## Global Constraints

- Rust 1.82 and stable both pass. Edition 2021. No new dependency: the count stays at four. tokio
  stays at 1.38+ with `rt` and `sync`; `time` and `macros` are for tests only.
- Nothing changes in how the three macros, `Connector`, `WiringError`, `Signal` or the `serde`
  encoders are used. `listener.rs`, `receiver.rs`, `signal.rs`, `encoding.rs` and the `emitter` and
  `receiver` macros are not touched.
- The three stderr lines stay exactly: `No receiver found for channel: {channel}`,
  `No handler found for {channel}.{route}`,
  `{channel}.{route} was emitted after disconnected and was not delivered`.
- Every atomic in the ledger uses `Ordering::SeqCst`, and every handled count is read before any sent
  count.
- No lock that a reaction may take is held while triggering. Library code takes std locks with
  `unwrap_or_else(PoisonError::into_inner)`, never `unwrap()`.
- No reaction calls component code, except at `Collected` and `Accepted`. No reaction drops a signal
  while it holds a lock.
- Everything builds for `wasm32-unknown-unknown` and `wasm32-wasip1`, so tasks start only through
  `ListenerHandle::spawn`.
- Write the lifetime of a borrowed moment out: `On<Handled<'_>, S>`, `&Handled<'_>`, and
  `for<'a> Trigger<Sent<'a>>` in a bound.
- Every public item is documented, and public docs never link to private items (`cargo doc` runs with
  `-D warnings`).
- In tests: components at module scope; each `connect()` inside `tokio::time::timeout`; each channel
  that a receiver on the `Connector` listens to present in every topology of that test binary.
- In unit tests: only `lifecycle_signals_keep_their_place` may send `Connector.connected`, or any
  `Source` or `Relay` signal, through a real `Scheme`. Its pause hook is global to the binary and
  blocks on those.
- The name is written `objectspell`, in lowercase. README links are absolute. Committed files hold no
  local paths.
- Commits: one line, imperative, no body, no trailer. Never push, never tag.

## What this plan adds to the spec

1. **`connect()` also waits for the close.** The spec's `finished()` waits for the listeners and for
   drain's tasks, and nothing else. So if every listener died, `connect()` would return `Ok(())`
   although nobody called `disconnect()`. 0.2.0 goes on waiting, and its CHANGELOG says so. To keep
   that, phase holds one `tokio::sync::Notify`, poked when it closes, and `finished()` waits for it
   first if anything listens (Tasks 4 and 7). Task 1 has the test.
2. **A fix: a rejected topology frees its components.** In 0.2.0 a listening component holds its
   dispatchers, and they hold the component, so one that is never started is never freed. The new
   wrapper keeps the dispatchers outside the component, which ends the loop (Task 7).
3. **A fix: `disconnected` goes out even if the `connect()` future was dropped.** In 0.2.0 only a
   running `connect()` could send it. Now whoever finds the silence does (Task 7).

## Review Focus

What the spec implies but none of its tests exercise, most likely first. Each has a test.

1. A user's own assertion fails in a current-thread `#[tokio::test]` while a topology runs: they see
   their assertion, not an abort. Task 1, `unwinding.rs`.
2. `select!` or `timeout` drops the `connect()` future: no panic, and the components keep running.
   Task 1, `running.rs`.
3. A component that only holds a resource and listens to nothing: it lives until `connect()` returns.
   Task 1, `running.rs`.
4. A handler panics during shutdown, last of all on `disconnecting`, or on `disconnected`:
   `connect()` still returns `Ok(())`, and the others hear `disconnected`. Task 1, `unwinding.rs`.
5. A component written by hand emits from its own task before it is linked and after the close:
   nothing is delivered, and nothing panics. Task 7, `by_hand.rs`.

## Files

Paths are under `objectspell/` unless they say otherwise.

| File | Its one job | Task |
|---|---|---|
| `src/omicron.rs` (new, public) | the traits `On` and `Trigger`, their rules, the turnstile example | 2 |
| `src/any_state.rs` | `AnyState` and `Facts` | 3, 7 |
| `src/moments.rs` (new) | the 14 moments, `Missing`, `CONNECTOR` | 4 to 7 |
| `src/points.rs` (new) | the point modules; for tests, `Recorder` and `Part` | 3 to 7 |
| `src/points/validation.rs` | the two wiring rules, and the first mistake | 3, 7 |
| `src/points/ledger.rs` | counting, and finding silence | 4, 6 |
| `src/points/phase.rs` | running, stopping, closed | 4 |
| `src/points/delivery.rs` | each emitter's queues; refusing after the close | 5, 7 |
| `src/points/lifecycle.rs` | the Connector's three signals | 5, 7 |
| `src/points/report.rs` | the three stderr lines | 5 |
| `src/points/drain.rs` | emptying a dead listener's queue | 6 |
| `src/points/listeners.rs` | starting the listeners | 7 |
| `src/scheme.rs` (new) | every list, and the private `Topology`; for tests, the pause hook | 6, 7 |
| `src/link.rs` (new, public) | `Link` and `LinkSlot` | 6 |
| `src/{emitter,state,connector,wiring}.rs`, `objectspell-macros/src/lib.rs` | shrink onto the above | 3, 6, 7 |
| `src/topology.rs` | deleted | 7 |

Tasks 4 to 6 copy what they need out of the old engine, and Task 7 deletes the originals, so the
old tests stay green until the switch.

## Commands

**The checks**, green at the end of every task:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo clippy -p objectspell --all-targets --features serde -- -D warnings
cargo test --workspace
cargo test -p objectspell --features serde
```

**The full list**, at Tasks 7 and 10: the checks, and

```bash
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps --workspace
cargo run -q -p simple && cargo run -q -p pubsub && cargo run -q -p pipeline   # each ends on its own
cargo clippy -p objectspell --target wasm32-unknown-unknown -- -D warnings
cargo clippy -p objectspell --target wasm32-unknown-unknown --features serde -- -D warnings
cargo check -p objectspell --target wasm32-wasip1
cargo tree -p objectspell --target wasm32-wasip1 -e normal                     # lists no wasm-bindgen
cargo +1.82 test --workspace
```

## Before Task 1

- [ ] `git status` is clean on `event-driven-internals` at `2ce6ef1`. Run the checks: 42 tests pass,
  and 8 more with `serde`.
- [ ] Save what `cargo run -q -p simple` and `cargo run -q -p pipeline` print, in the run's workspace.
  Task 7 compares against it.
- [ ] Copy this plan to `docs/plans/2026-12-20-event-driven-internals.md` and commit:
  `Add the implementation plan for the event-driven internals`.

A checkout of [portalcraft-rs](https://github.com/invertedpoint/portalcraft-rs) beside this one
depends on it by path, so it stops building at Task 3 and needs its next version to build again.

---

### Task 1: Pin what 0.2.0 does

Tests only. They describe 0.2.0, so they must pass before anything under `src/` changes.

**Files:**
- Create: `objectspell/tests/running.rs`, `unwinding.rs`, `waiting.rs`, `reports.rs`
- Modify: `objectspell/tests/validation.rs` (append), `CONTRIBUTING.md:52-62` (one row per new file)

**Interfaces:**
- Consumes: the public 0.2.0 API. Copy the header comment and the `Log`, `log`, `entries` and `run`
  helpers from `tests/shutdown.rs:1-32`.
- Produces: `Starter { go: Arc<Notify> }` and `First { log: Log }` in `running.rs`, for Task 7.

- [ ] **Step 1: Write `running.rs`.** One receiver on the Connector: `impl Starter for Connector`,
  where `started` calls `self.disconnect()`. Components:

- `Starter { go: Arc<Notify> }`: on `connected`, awaits `self.go.notified()`, then emits `started`.
- `First`, `Second`, `Third`, each `{ log: Log }`, from one `macro_rules!`: they log `connected`,
  `started` and `disconnected` by name. Their `disconnecting` does nothing.
- `Holder { _resource: Arc<()> }`: listens to nothing.
- `Seeker { resource: Weak<()>, log: Log }`: on `disconnected`, logs
  `format!("alive: {}", self.resource.upgrade().is_some())`.
- `Ping { rounds: Arc<AtomicUsize> }` and `Pong {}`: `Ping` emits `ping` on `connected`; `Pong`
  answers with `pong`; on `pong`, `Ping` adds one to `rounds`, sleeps 1 ms and emits `ping` again.

| Test | Connect | Assert |
|---|---|---|
| `every_components_first_signal_is_connected` (multi-thread, 4 workers) | `First, Starter, Second, Third`, after `go.notify_one()` | each of the three logs is `["connected", "started", "disconnected"]` |
| `a_component_lives_until_connect_returns` | `Starter, Holder, Seeker`, after `go.notify_one()` | `Seeker`'s log is `["alive: true"]`; afterwards the test's own `Weak` gives `None` |
| `dropping_connect_leaves_the_components_running` | `Starter, Ping, Pong` in a 50 ms timeout that must expire; `go` is never notified | within 10 s, `rounds` grows by at least 5 from its value at the drop |

- [ ] **Step 2: Write `unwinding.rs`.** The same `Starter` and receiver on the Connector.
  `Bystander { log }` logs all three Connector signals. `Fragile { on: &'static str }` panics with
  `"Fragile could not take it"` in the handler that `on` names: in `disconnecting` after sleeping
  50 ms, so that it is last; in `disconnected` at once. `Stuck {}` awaits
  `std::future::pending::<()>()` in `connected`.

| Test | Connect, after `go.notify_one()` | Assert |
|---|---|---|
| `a_handler_that_panics_last_on_disconnecting_does_not_stop_the_close` | `Starter, Fragile::init("disconnecting"), Bystander` | `run` returns, and the log is `["connected", "disconnecting", "disconnected"]` |
| `a_handler_that_panics_on_disconnected_does_not_keep_connect_from_returning` | the same, with `"disconnected"` | the same |

```rust
/// The runtime is dropped while this thread unwinds, and it drops every listener with it. A second
/// panic in there would abort the process and hide the user's own message.
#[test]
fn a_failed_assertion_while_a_topology_runs_is_reported_and_does_not_abort() {
    let outcome = std::panic::catch_unwind(|| {
        // a current-thread runtime with `enable_all`; inside `block_on`:
        //   tokio::spawn(connect (Starter, Stuck, Bystander)), with `go` never notified
        //   wait in a 5 s timeout until Bystander has logged `connected`
        panic!("the user's own assertion");
    });
    let payload = outcome.unwrap_err();
    assert_eq!(payload.downcast_ref::<&str>(), Some(&"the user's own assertion"));
}
```

- [ ] **Step 3: Write `waiting.rs`,** with no receiver on the Connector. `Idle {}` listens to nothing.
  `Mortal { died: Arc<AtomicBool> }` sets `died` and panics on `connected`.

| Test | Connect | Assert |
|---|---|---|
| `a_topology_with_no_listener_returns_at_once` | `Idle`, in a 10 s timeout | `Ok(Ok(()))` |
| `a_topology_whose_listeners_have_all_died_still_waits_for_disconnect` | `Mortal`, in a 300 ms timeout | `died` is set, and the timeout expired: nobody had called `disconnect()` |
| `a_connect_can_be_spawned` (plain `#[test]`) | not run: `assert_send(Connector::new().connect((Idle::default(),)))` | it compiles, with `fn assert_send<T: Send>(_: T) {}` |

- [ ] **Step 4: Write `reports.rs`,** which checks stderr by running itself again. Only the `Connector`
  listens to `Talker` (`said` → `disconnect()`), so each line appears once and in order. On
  `connected`, `Talker` calls `self.emitter_core.broadcast(Signal::new("Nobody", "spoke"))`, then the
  same with `Signal::new("Talker", "mumbled")`, then emits `said`. On `disconnected` it emits `said`
  again. `Loner` has an emitter nobody listens to, and emits on `disconnected`.

```rust
#[test]
fn what_goes_to_stderr_reads_as_it_always_has() {
    if std::env::var_os("OBJECTSPELL_TALK").is_some() {
        return talk(); // runs (Talker, Loner) to its end on a runtime of its own, in a 10 s timeout
    }
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "what_goes_to_stderr_reads_as_it_always_has", "--nocapture"])
        .env("OBJECTSPELL_TALK", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "the two unrouted signals were counted, so it ended");
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert_eq!(
        stderr.lines().collect::<Vec<_>>(),
        [
            "No receiver found for channel: Nobody",
            "No handler found for Talker.mumbled",
            "Talker.said was emitted after disconnected and was not delivered",
        ]
    );
}
```

- [ ] **Step 5: Append to `validation.rs`** the first mistake, in four cases, through `validate()`. New
  components: `Lost`, with receivers named `Zebra` and then `Absent`, neither connected. `Confused`,
  with a receiver named `Zebra` and then one named `Source` that misses `second`.

| Test | States | The mistake |
|---|---|---|
| `a_duplicate_name_is_reported_before_a_receiver_mistake` | `PartialSink, Source, Source` | `DuplicateName`, `Source` |
| `an_earlier_components_mistake_is_reported_first` | `Source, TypoSink, PartialSink` | `UnknownChannel` on `TypoSink` |
| `a_components_channels_are_checked_in_alphabetical_order` | `Source, Lost` | `UnknownChannel`, channel `Absent` |
| `both_checks_are_made_for_one_receiver_before_the_next` | `Source, PartialSink, TypoSink`; then `Source, Confused` | `MissingRoutes` on `PartialSink`; then on `Confused`, channel `Source` |

- [ ] **Step 6: Run**
  `cargo test -p objectspell --test running --test unwinding --test waiting --test reports --test validation`.
  Expected: all pass. If one fails, the test is wrong, not the library.

- [ ] **Step 7: Add the rows to CONTRIBUTING's table** (receivers on the Connector: one, one, none, one),
  run the checks, commit: `Pin 0.2.0's behaviour before rebuilding the internals`

---

### Task 2: omicron

**Files:**
- Create: `objectspell/src/omicron.rs`
- Modify: `objectspell/src/lib.rs:79-101` (add `pub mod omicron;`)

**Interfaces:**
- Produces, and does not re-export at the crate root:

```rust
/// A point's reaction to moment `M`. It may trigger more moments on `scheme`.
pub trait On<M, S> {
    /// React to `moment`. The scheme is only lent: a point never keeps it.
    fn on(&self, moment: &M, scheme: &S);
}
/// A scheme: it hands moment `M` to the points listed for it, in order.
pub trait Trigger<M> {
    /// Run every reaction to `moment`, and all that those reactions trigger, before returning.
    fn trigger(&self, moment: M);
}
```

- [ ] **Step 1: Write the unit tests** in `omicron.rs`, with no Tokio and no components. A scheme
  `Tiny { first: First, second: Second }` has two points that write to one shared log. `Plain` and
  `Outer` both list `first`, then `second`; `Inner` lists `second`. On `Outer`, `First` logs, triggers
  `Inner`, and logs again.

| Test | Do | Assert |
|---|---|---|
| `a_list_runs_in_its_order` | trigger `Plain` | `["first: plain", "second: plain"]` |
| `a_moment_triggered_inside_a_reaction_finishes_before_the_next_point_runs` | trigger `Outer` | `["first: outer", "second: inner", "first: outer done", "second: outer"]` |
| `a_point_is_tested_alone_on_a_scheme_that_only_records` | `first.on(&Outer, &recording)`, whose only impl is `Trigger<Inner>` | it recorded one `Inner` |

- [ ] **Step 2: Run** `cargo test -p objectspell --lib omicron`. Expected: it does not compile, because
  `On` and `Trigger` don't exist.

- [ ] **Step 3: Add the two traits and the module docs,** in this order:

1. What a point, a moment and a scheme are, in two or three sentences, and that objectspell's own
   internals are built on this.
2. The turnstile, as a doctest, with every `'_` written out. Moments `Passed<'a> { who: &'a str }` and
   `Full`. Points `Counter { room: u32, inside: Cell<u32> }`, which triggers `Full` when `inside`
   reaches `room`, and `Log(RefCell<Vec<String>>)`. Scheme `Turnstile { counter, log }`: `Passed` lists
   the log, then the counter; `Full` lists the log. With room for two, after Ann and Bob:
   `assert_eq!(*turnstile.log.0.borrow(), ["Ann passed", "Bob passed", "full"]);`
3. The spec's rules 1 to 9. Keep each title and its general sentences. Drop every sentence that names
   a part of objectspell (the ledger, phase, drain, `connect()`, `Emitted`, links).
4. The three Rust details from the spec's "omicron" section: `'_` in impl headers and methods, but
   `for<'a>` in bounds, with the errors; `S` stays `Sized`, and what `?Sized` would take; schemes are
   concrete types (E0275).
5. "What the first line doesn't name does not compile": a `compile_fail` block and its twin. Both
   import both traits and differ only in the first line: `impl<S> On<Passed, S> for Counter` fails at
   `scheme.trigger(Full)`, and `impl<S: Trigger<Full>> On<Passed, S> for Counter` compiles. Say why
   the twin is there: rustdoc doesn't check which error it got.

- [ ] **Step 4: Run** `cargo test -p objectspell omicron` and
  `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps -p objectspell`. Expected: 3 unit tests and 3
  doctests pass, and the docs build without a warning.

- [ ] **Step 5: Run the checks, commit:** `Add omicron, the core the internals will be built on`

---

### Task 3: Facts

Each component says what it is once, in plain data, instead of answering async questions again and
again. The old engine stays and reads the facts.

**Files:**
- Create: `objectspell/src/points.rs` (`pub(crate) mod validation;`), `src/points/validation.rs`
- Modify: `src/any_state.rs:27-37`, `src/state.rs:157-221,349-356`, `src/wiring.rs:88-145`,
  `src/connector.rs:99-127`, `src/lib.rs:79-113`, `objectspell-macros/src/lib.rs:252-319`
- Test: `objectspell/tests/wiring.rs` (all five rewritten)

**Interfaces:**
- Produces:

```rust
/// What the library needs to know about a component. Fixed once the component is made.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Facts {
    /// The component's name, which is the channel its signals travel on.
    pub name: String,
    /// The signals it sends.
    pub routes: Vec<&'static str>,
    /// The channels it listens to: everything its receivers take, the built-in Connector receiver and
    /// any generic ones included. Wiring goes by this. A listening component without `Connector` here
    /// never hears `disconnected`, and `connect()` waits for it forever.
    pub channels: BTreeSet<String>,
    /// What was written for it: channel to routes. Only this is checked.
    pub declared: BTreeMap<String, BTreeSet<String>>,
}
impl Facts { pub fn new(name: impl Into<String>) -> Self }            // the rest empty

// AnyState: `channels`, `emitter_name`, `emitter_routes` and `declared_routes` become one method:
fn facts(&self) -> &Facts;

// StateCore: `channels` and `declared_routes` become one method, computed from `dispatchers`. The
// field `declared` goes, and so does the branch in `register` that filled it.
pub fn routes(&self) -> BTreeMap<String, BTreeSet<String>>;

// points/validation.rs. The first two return every mistake they find, in order.
pub(crate) fn names(facts: &[&Facts]) -> Vec<WiringError>;            // one per name already taken
pub(crate) fn receivers(facts: &[&Facts]) -> Vec<WiringError>;        // both checks, receiver by receiver
pub(crate) fn first_mistake(facts: &[&Facts]) -> Option<WiringError>; // of names, or else of receivers
```

- [ ] **Step 1: Rewrite `tests/wiring.rs` on `facts()`,** keeping the five test names. The second one
  still starts a listener until Task 7; the others become plain `#[test]`s.

```rust
// a_receiver_declared_in_a_test_binary_is_registered
assert_eq!(ponger.facts().channels, BTreeSet::from(["Connector".into(), "Pinger".into()]));
// a_component_that_listens_to_nothing_gets_no_listener: keep its second assertion
assert!(pinger.facts().channels.is_empty());
// a_component_reports_the_routes_it_declares
assert_eq!(pinger.facts().name, "Pinger");
assert_eq!(pinger.facts().routes, ["ping"]);
// a_component_with_no_emitter_block_declares_no_routes
assert!(ponger.facts().routes.is_empty());
// declared_routes_exclude_the_built_in_connector_receiver
let written = BTreeMap::from([("Pinger".to_string(), BTreeSet::from(["ping".to_string()]))]);
assert_eq!(ponger.facts().declared, written);
```

- [ ] **Step 2: Write the two rule tests** in `points/validation.rs`, on facts written by hand. A helper
  turns mistakes into short lines, because `WiringError` has no `PartialEq` and gets none.

| Test | Facts | The whole list |
|---|---|---|
| `the_name_rule_returns_every_mistake_in_order` | components `A, B, A, B, A` | `duplicate A`, `duplicate B`, `duplicate A` |
| `the_receiver_rule_returns_every_mistake_in_order` | `Source` sends `first`, `second`. `Early` declares `Source: {first}` and `Absent: {x}`. `Late` declares `Zeta: {y}` and `Source: {}` | `Early listens to unknown Absent`, `Early.Source misses second`, `Late.Source misses first, second`, `Late listens to unknown Zeta` |

- [ ] **Step 3: Run** `cargo test -p objectspell`. Expected: it does not compile (`facts`, `names`).

- [ ] **Step 4: Implement.** `validate` becomes `first_mistake` over the states' facts; its comment on why
  names come first moves to that function. `connect()` reads `facts().name` and `facts().channels`. The
  generated wrapper gains a `facts` field, filled in `into_state()`: `name` from
  `emitter_core.channel_name`, `routes` from `emitter_routes_of`, `declared` from `state_core.routes()`
  before `install_connector_receiver()`, and `channels` from its keys after. In `state.rs`,
  `a_core_that_listens_to_nothing_is_given_no_connector` asserts `core.routes().is_empty()`. Re-export
  `Facts` beside `AnyState`.

- [ ] **Step 5: Run the checks, commit:**
  `Give each component its facts once, and check the wiring with two plain rules`

---

### Task 4: Silence: the ledger and phase

**Files:**
- Create: `objectspell/src/moments.rs`, `src/points/ledger.rs`, `src/points/phase.rs`
- Modify: `src/points.rs` (modules, `Recorder`), `src/lib.rs` (`mod moments;`; `moments` and `points`
  carry `#[allow(dead_code)]` until Task 7)

**Interfaces:**
- Consumes: `On`, `Trigger` (Task 2).
- Produces, all `pub(crate)`:

```rust
pub const CONNECTOR: usize = 0; // the Connector is always the first component
pub struct Sending { pub from: usize, pub copies: u64 }
pub struct NotSent { pub from: usize }
pub struct Handled<'a> { pub listener: usize, pub queue: &'a UnboundedReceiver<Signal> }
pub struct StopAsked;
pub struct Stopping;
pub struct Quiet;
pub struct Closed;

// Ledger::new(components: usize); for tests, totals(&self) -> (u64, u64), sent and handled.
// On<Sending, S>; with S: Trigger<Quiet>: On<NotSent, S>, On<Handled<'_>, S>, On<Stopping, S>

// Phase::new(); async closed(&self); for tests, is_closed(&self) -> bool.
// On<StopAsked, S> with S: Trigger<Stopping>; On<Quiet, S> with S: Trigger<Closed>

/// Tests only: a scheme with no points, which writes down what it is asked to trigger.
#[derive(Default)] pub struct Recorder(RefCell<Vec<String>>);
// taken(&self) -> Vec<String> returns the lines and forgets them.
```

`Recorder` implements `Trigger` for every moment a point triggers, one line each: `quiet`, `stopping`,
`closed`; from Task 5 also `emitted {from} {channel}.{route}`, `sending {copies} from {from}`,
`sent {channel}.{route}`, `not sent from {from}`, `refused {channel}.{route}`.

- [ ] **Step 1: Write the ledger's tests,** on a `Recorder`. Every `Handled` carries an empty queue.

| Test | First, with nothing taken | Then, with `["quiet"]` taken |
|---|---|---|
| `a_topology_is_quiet_only_when_everything_sent_is_handled` | 2 copies sent, `Stopping`, one `Handled` | the second `Handled` |
| `silence_is_announced_only_once_stopping` | 1 copy sent, one `Handled` | `Stopping` |
| `a_count_taken_back_is_not_counted` | 1 copy sent, `Stopping` | `NotSent` |
| `a_failed_send_takes_its_count_back_and_the_live_copy_still_counts` | 2 copies sent, `Stopping`, one `NotSent` | `Handled`, for the live copy |

- [ ] **Step 2: Write phase's tests**

| Test | Do | Assert |
|---|---|---|
| `stopping_happens_once` | `StopAsked` twice | `["stopping"]` |
| `silence_closes_a_stopping_topology_once` | `Quiet` while running: nothing. Then `StopAsked`, `Quiet`, `Quiet` | `["stopping", "closed"]` |
| `a_quiet_inside_closeds_list_does_nothing` | a scheme `Looping { phase: Phase, closed: Cell<u32> }`, whose list for `Closed` adds one to `closed` and hands phase another `Quiet`. `StopAsked`, `Quiet` | `closed` is 1 |
| `two_quiets_at_once_close_once` | 200 rounds: a new `Phase`, `StopAsked`, then two scoped threads that leave a `Barrier` together, each with a `Quiet`. The scheme counts `Closed` in an `AtomicUsize` | 1 in every round |
| `closed_resolves_once_the_topology_has_closed` (`#[tokio::test]`) | `closed()` in a 20 ms timeout expires. Then `StopAsked` and `Quiet`, with nobody waiting | `closed()` in a 5 s timeout resolves |

- [ ] **Step 3: Run** `cargo test -p objectspell --lib points`. Expected: it does not compile.

- [ ] **Step 4: Implement the ledger:** `{ sent: Vec<Count>, handled: Vec<Count>, stopping: AtomicBool }`.
  Copy `Count` from `topology.rs:19-43` with its comment (128-byte alignment, `SeqCst` inside).
  `Handled` adds one, then looks for silence only if stopping and `queue.is_empty()`, in that order.
  `NotSent` takes one back, then looks if stopping. `Stopping` sets the flag, then looks. Two comments
  belong here: why handled is read before sent (`topology.rs:139-143`), and why all of it is `SeqCst`
  (the spec's two people who each leave a note and then look for the other's).

- [ ] **Step 5: Implement phase:** `{ state: AtomicU8, closing: Notify }`, with `RUNNING`, `STOPPING` and
  `CLOSED`. Each change is one `compare_exchange`, made before it triggers. After triggering `Closed`
  it calls `closing.notify_one()`, which keeps the poke if nobody waits yet. `closed()` awaits
  `closing.notified()`; only `connect()` calls it, once.

- [ ] **Step 6: Run the checks, commit:**
  `Add the ledger and phase, the points that find silence and close on it`

---

### Task 5: Signals: delivery, lifecycle and report

**Files:**
- Create: `objectspell/src/points/delivery.rs`, `lifecycle.rs`, `report.rs`
- Modify: `src/moments.rs`, `src/points.rs` (modules; the `Recorder` lines listed in Task 4)

**Interfaces:**
- Consumes: `CONNECTOR`, `Closed`, `Stopping`, `Sending`, `NotSent`, `Recorder` (Task 4).
- Produces, all `pub(crate)`:

```rust
pub struct Emitted { pub from: usize, pub signal: Signal }
pub struct Sent<'a> { pub signal: &'a Signal } // read only in tests: #[cfg_attr(not(test), allow(dead_code))]
pub struct Refused<'a> { pub signal: &'a Signal }
#[derive(Clone, Copy, Debug, PartialEq)] pub enum Missing { Channel, Route }
pub struct Unrouted<'a> { pub signal: &'a Signal, pub missing: Missing }

// Delivery::new()
// wire(&self, queues: Vec<Vec<UnboundedSender<Signal>>>): one list per component, set once
// queues(&self, from: usize) -> &[UnboundedSender<Signal>]: empty before `wire`
// On<Closed, S>; On<Emitted, S> where
//     S: Trigger<Sending> + for<'a> Trigger<Sent<'a>> + Trigger<NotSent> + for<'a> Trigger<Refused<'a>>

pub struct Lifecycle; // with S: Trigger<Emitted>: On<Stopping, S>, On<Closed, S>
pub struct Report;    // On<Refused<'_>, S>, On<Unrouted<'_>, S>: each prints one line with eprintln!
pub fn refusal(signal: &Signal) -> String;
pub fn unrouted(signal: &Signal, missing: Missing) -> String;
```

- [ ] **Step 1: Write the tests,** on a `Recorder`. `opened(from)` is
  `Emitted { from, signal: Signal::new("Gate", "opened") }`. `live` is a sender whose receiver is kept,
  and `dead` one whose receiver is dropped.

| Test | Wired, then done | `taken()` |
|---|---|---|
| `copies_go_out_in_list_order_and_a_failed_one_is_not_sent` | `[[], [dead, live]]`; `opened(1)` | `["sending 2 from 1", "not sent from 1", "sent Gate.opened"]`, and `live`'s queue holds it |
| `a_closed_topologys_emitters_refuse_to_send` | `[[], [live]]`; `Closed`, `opened(1)` | `["refused Gate.opened"]`, and the queue is empty |
| `closing_is_seen_by_every_emitter` | `[[], [live], [live]]`; `Closed`, `opened(1)`, `opened(2)` | `["refused Gate.opened", "refused Gate.opened"]` |
| `the_lifecycle_emitter_sends_after_the_topology_is_closed` | `[[live]]`; `Closed`, `opened(CONNECTOR)` | `["sending 1 from 0", "sent Gate.opened"]` |
| `an_emitter_nobody_listens_to_does_nothing_even_after_the_close` | `[[], []]`; `opened(1)`, `Closed`, `opened(1)` | empty |
| `stopping_sends_disconnecting_and_closing_sends_disconnected` (lifecycle) | `Stopping`, `Closed` | `["emitted 0 Connector.disconnecting", "emitted 0 Connector.disconnected"]` |
| `the_refusal_line_names_the_signals_channel_and_route` (report) | copied from `emitter.rs:180-186` | |
| `an_unrouted_line_says_what_was_missing` (report) | `Nobody.spoke` with `Missing::Channel`; `Talker.mumbled` with `Missing::Route` | `No receiver found for channel: Nobody`; `No handler found for Talker.mumbled` |

- [ ] **Step 2: Run** `cargo test -p objectspell --lib points`. Expected: it does not compile.

- [ ] **Step 3: Implement.** Delivery holds `queues: OnceLock<Vec<Vec<UnboundedSender<Signal>>>>` and
  `closed: AtomicBool` (`SeqCst`). On `Emitted`: with no queues it does nothing; closed and not from
  `CONNECTOR`, it triggers `Refused`; otherwise it triggers `Sending` for every copy before the first
  goes out, then for each queue `Sent` or `NotSent`. Keep the comment at `emitter.rs:79-80`. Lifecycle
  emits `Signal::new("Connector", route)` from `CONNECTOR`. `refusal`'s docs keep what
  `emitter.rs:98-102` says about who can still emit after the close.

- [ ] **Step 4: Run the checks, commit:** `Add the delivery, lifecycle and report points`

---

### Task 6: The scheme, links and drain

**Files:**
- Create: `objectspell/src/scheme.rs`, `src/link.rs`, `src/points/drain.rs`
- Modify: `src/moments.rs`, `src/points/ledger.rs`, `src/points.rs`, `src/lib.rs` (`mod scheme;`,
  `pub mod link;`, re-export `Link` and `LinkSlot`; `#[allow(dead_code)]` on both until Task 7),
  `src/emitter.rs:92-93,110-138` (the pause hook moves out), `src/connector.rs:182-193` (its `use` and
  comment)

**Interfaces:**
- Consumes: everything from Tasks 4 and 5.
- Produces:

```rust
pub(crate) struct ListenerDied {
    pub listener: usize,
    pub queue: Cell<Option<UnboundedReceiver<Signal>>>, // taken once, by drain
    pub in_hand: bool,
    pub link: Link,
}

// Scheme::new(components: usize); pub(crate) fields delivery, lifecycle, ledger, phase, drain, report
// #[cfg(test)] pub(crate) mod pause, with `set` and `after_send` both pub(crate)

/// A component's handle on the library's internals. Opaque: pass it on.
#[derive(Clone)] pub struct Link { scheme: Arc<Scheme>, component: usize }
// pub(crate): new(scheme: &Arc<Scheme>, component: usize), emitted(&self, signal: Signal),
//   stop_asked(&self), handled(&self, queue: &UnboundedReceiver<Signal>),
//   unrouted(&self, signal: &Signal, missing: Missing),
//   died(&self, queue: UnboundedReceiver<Signal>, in_hand: bool); for tests, component(&self) -> usize

/// Where an emitter keeps its link. Cheap to clone; every clone is the same slot.
#[derive(Clone)] pub struct LinkSlot(Arc<OnceLock<Link>>);
// pub: set(&self, link: Link), which ignores a second link. pub(crate): new(), get(&self) -> Option<&Link>

// Drain::new(); take(&self) -> Vec<ListenerHandle>; On<ListenerDied, S>
// Ledger gains On<ListenerDied, S> with S: Trigger<Quiet>
```

- [ ] **Step 1: Write the tests,** on a real `Arc<Scheme>` for two components. `connector` is the link of
  component 0 and `listener` of component 1. The three in `drain.rs` are `#[tokio::test]`s, and
  `finish` awaits the tasks from `scheme.drain.take()` in a 5 s timeout.

| Test (file) | Do | Assert |
|---|---|---|
| `stopping_runs_to_disconnected_on_the_last_handled` (`scheme.rs`) | wire `[[tx], []]`; `connector.stop_asked()` twice. Then take the signal and call `listener.handled(&queue)` | first the queue holds one `disconnecting` and nothing else; then one `disconnected` and nothing else |
| `a_dead_queue_while_stopping_ends_in_one_close` (`scheme.rs`) | wire `[[dead], []]`; `connector.stop_asked()` | `phase.is_closed()`, and `ledger.totals()` is `(0, 0)`: rule 8's loop ended |
| `signals_left_in_a_dead_queue_do_not_keep_the_topology_active` (`drain.rs`) | `Sending` with 2 copies, two signals in a queue, then closed; `listener.died(queue, false)`; `finish` | totals `(2, 2)` |
| `a_signal_that_lands_in_a_handed_over_queue_is_counted` (`drain.rs`) | a queue left open, standing in for a closed one with a send still under way: `died`, `yield_now`, `Sending` with 1 copy, send it, drop the sender; `finish` | totals `(1, 1)` |
| `drains_task_ends_while_a_sender_is_still_held` (`drain.rs`) | an empty, closed queue: `died`, `finish`, and only then drop the sender | `finish` returns |
| `a_listener_that_dies_last_leaves_silence` (`ledger.rs`, on a `Recorder`) | 1 copy sent, `Stopping`, then `ListenerDied { listener: 1, queue: Cell::new(None), in_hand: true, link }` | `["quiet"]` |
| `a_second_link_is_ignored` (`link.rs`) | set a link for component 1, then, through a clone of the slot, one for component 0 | `slot.get()` is still the link of component 1 |

- [ ] **Step 2: Run** `cargo test -p objectspell --lib`. Expected: it does not compile.

- [ ] **Step 3: Implement the scheme.** One `impl Trigger<M> for Scheme` per moment, in the order of the
  spec's tables, and nowhere else. The file's docs say that this is the only place that names every
  point. `Sent`'s list is empty; in tests it calls `pause::after_send(moment.signal)`. Move the `pause`
  module here from `emitter.rs`, and let the old `broadcast` call it from here. Three lists so far have
  two entries:

| Moment | Its list, in order | Why this order |
|---|---|---|
| `ListenerDied` | ledger, drain | the signal in hand is counted before the queue is given away |
| `Stopping` | lifecycle, ledger | `disconnecting` is counted before anyone looks for silence |
| `Closed` | delivery, lifecycle | everyone else is refused before `disconnected` goes out |

- [ ] **Step 4: Implement links, drain, and the ledger's reaction.** The ledger adds one if `in_hand`,
  then looks if stopping. Drain takes the queue, spawns the task with `ListenerHandle::spawn`, and only
  then locks its list. The task's loop, with a comment on why it is enough (on a closed queue, tokio's
  `recv()` returns `None` only once no send is still under way):

```rust
while let Some(signal) = queue.recv().await {
    drop(signal); // before it is counted: a parameter's own `Drop` may emit
    link.handled(&queue);
}
```

- [ ] **Step 5: Run** `cargo test -p objectspell --lib`. Expected: all pass.

- [ ] **Step 6: Check that the order is pinned.** Swap the two lines of `Stopping`'s list and run
  `stopping_runs_to_disconnected_on_the_last_handled`. Expected: it fails, with `disconnected` where
  `disconnecting` belongs. Swap them back.

- [ ] **Step 7: Run the checks, commit:** `Add the scheme, links, and drain for a dead listener's queue`

---

### Task 7: The switch

`connect()` moves onto the scheme, and the old engine goes. This is the one large commit.

**Files:**
- Create: `objectspell/src/points/listeners.rs`, `objectspell/tests/by_hand.rs`
- Modify: `src/moments.rs`, `src/points.rs`, `src/points/{validation,delivery,lifecycle}.rs`,
  `src/scheme.rs`, `src/any_state.rs`, `src/emitter.rs` (shrinks to a name and a link slot),
  `src/state.rs:82-164,242-313,349-356`, `src/connector.rs:43-178`, `src/wiring.rs:88-145`,
  `src/lib.rs:11-15,79-113`, `objectspell-macros/src/lib.rs:252-328`, `CONTRIBUTING.md:52-65`
- Delete: `objectspell/src/topology.rs`
- Test: `objectspell/tests/wiring.rs`, `validation.rs`, `running.rs`

**Interfaces:**
- Consumes: everything above.
- Produces, public unless marked:

```rust
pub trait AnyState: Send + Sync { // no async_trait any more
    /// What the library needs to know about this component.
    fn facts(&self) -> &Facts;
    /// The sending half of its queue, if it has one. Every signal must come through an emitter: one
    /// pushed in directly is counted as handled but never as sent, so the topology can end early, or
    /// never.
    fn queue(&self) -> Option<UnboundedSender<Signal>>;
    /// Give its emitter the link, with `LinkSlot::set`. A component that sends nothing ignores it.
    fn take_link(&self, link: Link);
    /// Start its listener with `StateCore::spawn_listener`, the only one that counts. `None` for a
    /// component that listens to nothing.
    fn start_listener(&self, link: Link) -> Option<ListenerHandle>;
}

// EmitterCore { pub channel_name: String, link: LinkSlot }: `connect` goes, `broadcast` keeps its
// signature, and these are new:
pub fn link_slot(&self) -> LinkSlot;
pub(crate) fn link(&self) -> Option<&Link>; // for `disconnect()`
// StateCore:
pub fn spawn_listener(&mut self, link: Link) -> Option<ListenerHandle>;
```

- Produces, private:

```rust
pub(crate) struct Collected<'a> { pub components: &'a [&'a dyn AnyState] }
pub(crate) struct Accepted<'a> { pub components: &'a [&'a dyn AnyState], pub links: Vec<Link> }
// Validation: On<Collected<'_>, S>; take(&self) -> Option<WiringError>, the first mistake
// Listeners: On<Accepted<'_>, S>; take(&self) -> Vec<ListenerHandle>
// On<Accepted<'_>, S> for Delivery, and for Lifecycle with S: Trigger<Emitted>

// scheme.rs: what `connect()` and `validate()` hold. It triggers only `Collected` and `Accepted`.
pub(crate) struct Topology { scheme: Arc<Scheme>, components: usize }
// new(components: &[&dyn AnyState]), verdict(&self) -> Option<WiringError>, links(&self) -> Vec<Link>,
// async finished(&self)
```

- [ ] **Step 1: Write the red integration tests.** In `by_hand.rs`, the one receiver on the Connector is
  `impl Knocker for Connector` (`knocked` → `disconnect()`). `Knocker { facts: Facts, emitter: Arc<EmitterCore> }`
  implements `AnyState` and `Connectable` by hand, and only sends. `Door { log }` uses the macros and
  logs `connected` and `knocked`. `Ear` is written by hand around a `std::sync::Mutex<StateCore>`, with
  a `SignalDispatcher` of its own that logs `heard`. It reads `routes()` before
  `install_connector_receiver()` for `declared` and after it for `channels`, and ignores its link.

| Test (file) | Do | Assert |
|---|---|---|
| `a_rejected_topology_drops_its_components` (`validation.rs`) | `Guest { _resource: Arc<()> }` has a receiver named `Sauce`; connect `Source, Guest` | `UnknownChannel`, and then `Arc::strong_count(&resource)` is 1 |
| `a_dropped_connect_still_ends_with_disconnected` (`running.rs`) | connect `Starter, First` in a 50 ms timeout that must expire; then `go.notify_one()` | within 10 s the log is `["connected", "started", "disconnected"]` |
| `a_shared_emitter_reaches_the_topology_only_while_it_runs` (`by_hand.rs`) | broadcast `Knocker.knocked` before connecting `Knocker, Door`; from a spawned task once `Door` has logged `connected`; and again after `connect()` returned | `Door`'s log is `["connected", "knocked"]` |
| `a_component_with_its_own_core_listens_and_stops` (`by_hand.rs`) | `Knocker, Door, Ear`, with the one knock from the spawned task | `connect()` returns, and `Ear`'s log is `["heard"]` |

- [ ] **Step 2: Run** `cargo test -p objectspell --test validation --test running`. Expected: exactly the
  two new tests fail (a count of 2 instead of 1; the 10 s timeout). `--test by_hand` does not compile.

- [ ] **Step 3: Write the red unit tests.** For tests, `points.rs` gains `Part`: a hand-made `AnyState`
  with facts, a queue, a `LinkSlot` and a `listens: bool`, whose listener is an empty task.

- `delivery.rs`, `each_emitter_gets_its_listeners_queues_in_component_order`. Components: the
  Connector (hears `Gate`), `Gate`, `Left` and `Right` (both hear `Gate` and `Connector`). After
  `Accepted`, `queues(1)` is the Connector's, `Left`'s, `Right`'s, and `queues(0)` is `Left`'s,
  `Right`'s, compared with `same_channel`. Each `Part`'s slot holds its own index.
- `lifecycle.rs`, `starting_sends_connected`: `Accepted`, with no components, gives
  `["emitted 0 Connector.connected"]`.
- `listeners.rs`, `only_components_that_listen_are_started`: of one that listens and one that doesn't,
  `take()` returns one handle. And `a_component_that_listens_to_nothing_gets_no_listener`: for a macro
  component `Mute {}`, `start_listener(Link::new(&scheme, 0))` is `None`.

- [ ] **Step 4: Implement the new moments, points and lists.** `Collected` lists validation. `Accepted`
  lists delivery, lifecycle, listeners, with the spec's three comments. Delivery gives each emitter the
  queues of the components whose `channels` hold its name. It calls `wire` before it hands out any
  link, because a component's own task may emit as soon as it has one. Listeners calls
  `start_listener` before it takes its own lock. `Topology::finished()` differs from the spec's sketch:

```rust
/// Wait for the close, then for every listener, then for every task drain started.
///
/// The close comes first because listeners can all die before anyone calls `disconnect()`, and
/// `connect()` waits for that call. With no listener nothing ever runs, so there is nothing to wait
/// for. A dying listener starts its drain task before its own handle resolves, so none is missed.
pub(crate) async fn finished(&self) {
    let listeners = self.scheme.listeners.take();
    if listeners.is_empty() {
        return;
    }
    self.scheme.phase.closed().await;
    for listener in listeners {
        listener.finished().await;
    }
    for task in self.scheme.drain.take() {
        task.finished().await;
    }
}
```

- [ ] **Step 5: Move the emitter and the listener onto links.** `broadcast` hands the signal to the link,
  or does nothing without one. In `state.rs` the `Queue` guard holds `{ rx, link, in_hand }`: `finish()`
  triggers `Handled`; dropped while panicking, it closes the queue and calls `link.died(rx, in_hand)`.
  `listen` looks handlers up with
  `fn handlers<'a>(dispatchers: &'a Dispatchers, signal: &Signal) -> Result<&'a [Box<dyn SignalDispatcher>], Missing>`
  and, on `Err(missing)`, calls `link.unrouted(&signal, missing)`. Either way it drops the signal and
  then calls `finish()`: silence is now checked on the spot, and a parameter's own `Drop` may emit.

- [ ] **Step 6: Rewrite the generated wrapper.** Fields: `_component: Arc<tokio Mutex<T>>`, `facts`,
  `slot: LinkSlot`, `core: std::sync::Mutex<StateCore>`. `_component` is never read and must stay: it
  keeps a component alive until `connect()` returns, even one that listens to nothing. The order in
  `into_state(mut self)` matters:

```rust
let target_id = std::any::TypeId::of::<#name>();
let mut facts = objectspell::Facts::new(self.emitter_core.channel_name.clone());
facts.routes = objectspell::emitter_routes_of(target_id);
let slot = self.emitter_core.link_slot();
// The queue and the dispatchers leave the component, so its listener starts without its lock.
let mut core = std::mem::take(&mut self.state_core);
let component = std::sync::Arc::new(objectspell::tokio::sync::Mutex::new(self));
// … apply every registration for `target_id` to `core`, as today …
facts.declared = core.routes(); // before the built-in receiver: only what was written
core.install_connector_receiver(); // after the hand-written ones, so theirs runs first
facts.channels = core.routes().into_keys().collect();
```

- [ ] **Step 7: Rewrite `connect()`, `validate()` and `disconnect()`** as in the spec's section of that
  name. The Connector comes first: `let mut states = vec![self.into_state()];`, then
  `components.into_states(&mut states);`. The Connector's three emitter methods all carry
  `#[allow(dead_code)]` now, because lifecycle emits these signals by name.

- [ ] **Step 8: Delete the old engine:** `topology.rs`, its re-export, what is left of it in `emitter.rs`,
  every `#[allow(dead_code)]` from Tasks 4 to 6, and the ten old tests that have replacements:

| Old test | Replaced in |
|---|---|
| `a_topology_is_quiet_only_when_everything_sent_is_handled`, `a_count_taken_back_is_not_counted`, `a_failed_send_takes_its_count_back_and_wakes_a_stopping_topology` | `points/ledger.rs` |
| `stopping_happens_once` | `points/phase.rs` |
| `closing_is_seen_by_every_clone`, `a_closed_topologys_emitters_refuse_to_send`, `the_lifecycle_emitter_sends_after_the_topology_is_closed` | `points/delivery.rs` |
| `the_refusal_line_names_the_signals_channel_and_route` | `points/report.rs` |
| `signals_left_in_a_dead_queue_do_not_keep_the_topology_active`, `a_signal_that_lands_in_a_handed_over_queue_wakes_changed` | `points/drain.rs` |

  In `tests/wiring.rs`, the second test loses its listener half (Step 3 has it) and its async. In
  `state.rs`, the test that calls `spawn_listener` passes a link.

- [ ] **Step 9: Correct the docs in the code.** `disconnected` is sent by whoever finds the silence, not
  by `connect()`: fix `lib.rs:11-15`, `connector.rs:54-82` and `158-166`, and `state.rs:148-156`. In
  CONTRIBUTING, add `by_hand.rs` to the table, and under it the rule about the pause hook from Global
  Constraints.

- [ ] **Step 10: Run the full list.** Expected: all green; the tests from Task 1 pass unchanged; `simple`
  and `pipeline` print what they printed before Task 1.

- [ ] **Step 11: Check that two orders are pinned,** undoing each change after it:
  - In `Accepted`'s list, move lifecycle below listeners. `lifecycle_signals_keep_their_place` must
    fail, because other signals reach `Witness` before `connected`.
  - In `finished()`, remove the line that waits for the close.
    `a_topology_whose_listeners_have_all_died_still_waits_for_disconnect` must fail.

- [ ] **Step 12: Commit:** `Move connect() onto the scheme and drop Topology`

---

### Task 8: Measure it (main session)

The spec's "What to measure" is the rule here, the bars included.

**Files:** in `objectspell-bench`: create `harness/src/bin/start.rs`, modify `harness/bench.sh`. Nothing
in this repository.

- [ ] **Step 1: Check the power.** `pmset -g batt` must say `AC Power`. If not, ask the maintainer to plug
  the machine in.

- [ ] **Step 2: Make the two worktrees** from this repository's root:

```bash
git worktree add --detach ../objectspell-bench/v0.2.0 v0.2.0
git worktree add --detach ../objectspell-bench/rebuild HEAD
```

- [ ] **Step 3: Write the `start` case** after `stop.rs`, with 10 and with 100 components. The span starts
  right before `connect()` is called, on components that already exist. The `connected` handlers share
  a counter, and the one that brings it to the number of components ends the span and pokes a `Notify`.
  A separate starter waits for that poke before it makes the Connector disconnect, so stopping isn't
  measured. Add `start` to the loop in `bench.sh`.

- [ ] **Step 4: Run two rounds** under `caffeinate -i`, the second in reverse order, into
  `results-0.3.0.txt`. Each version and round takes two calls, `./bench.sh VERSION 15` and
  `./bench.sh VERSION 101`. Read `chain`, `fanout` and `fanin` from the first, `stop` and `start` from
  the second.

- [ ] **Step 5: Judge.** In each round, each median may be above 0.2.0's by at most 5% (`chain`,
  `fanout`, `fanin`) or 3% (`stop`, `start`), or by 0.2.0's own change between its two rounds if that is
  larger. A case that fails both rounds fails. One that fails a single round gets two more rounds of
  both versions, and the average of each version's four medians decides.

- [ ] **Step 6: If a case fails,** try its likely cause first, then measure again:
  - `start`: `mem::take` in `into_state()` leaves an unused second queue in each component.
  - `stop` with 100: after the close, each `Handled` still adds up every count. Let the ledger react to
    `Closed` by clearing its `stopping`.

  If it still fails, stop and report the numbers. "Costs measurably more" is one of the spec's
  anti-goals, so then the design is in question, not the code.

- [ ] **Step 7: Remove both worktrees.** Measure again if code under `objectspell/src` or
  `objectspell-macros/src` changes later, in Task 9 or after a review.

---

### Task 9: The freeze gate, on portalcraft-rs (main session)

From 0.3.0 on, changing the two traits is a breaking release, so a second library uses them first. The
spec's "omicron for other libraries" sets the gate.

**Files:** in a worktree of portalcraft-rs, on the local branch `omicron-gate`, which is never pushed:
modify `portalcraft/src/{stand_in,portal,hub,session,testing}.rs`; create `portalcraft/src/points.rs`
and `docs/proposals/omicron-points.md`.

- [ ] **Step 1: Make the worktree** beside this repository, where its path dependency resolves:
  `git -C ../portalcraft-rs worktree add -b omicron-gate ../portalcraft-omicron lowercase-objectspell`

- [ ] **Step 2: Move its hand-written code to the new API,** as the spec's "What portalcraft-rs changes"
  lists it. `Injector` holds an `Arc<EmitterCore>` with no mutex, and passes its link to `link_slot()`.
  `StandIn` and `PortalState` hold `Facts`. `PortalState` keeps its core in a `std::sync::Mutex`. It
  reads `routes()` for `declared` where `portal.rs:92` reads `declared_routes()`, and for `channels`
  after `install_connector_receiver()`, so that `Connector` is among them. Rewrite
  `a_stand_in_emits_under_its_channel_with_its_routes` on `facts()`. The helper `receiver_of` can't
  work any more: switch off, with `#[cfg(any())]`, the helper and the other 13 tests, which all use it.

- [ ] **Step 3: Run** `cargo test`. Expected: its integration tests pass: contracts, native session,
  portal wiring, shutdown and wiring.

- [ ] **Step 4: Draft its points table** in `docs/proposals/omicron-points.md`: every moment, what triggers
  it, and who reacts in what order, for hellos, sessions, importing, exporting and shutting down. At
  most a page; portalcraft's own proposal starts from this.

- [ ] **Step 5: Write the session point** in `portalcraft/src/points.rs`:

```rust
pub(crate) struct FrameRead<'a> { pub session: u64, pub payload: &'a [u8] } // lent, not copied
pub(crate) struct Imported { pub signal: Signal }

/// Decodes the frames a session reads: `Message::from_payload`, then the contract's `decode`.
impl<S: Trigger<Imported>> On<FrameRead<'_>, S> for Reader { … }
/// Emits an imported signal from its stand-in: an objectspell signal, inside a reaction.
impl<S> On<Imported, S> for Importer { … }

/// What a session's task keeps. `frame_read(&self, payload: &[u8])` is all it can trigger.
#[derive(Clone)] pub(crate) struct SessionHandle { scheme: Arc<PortalScheme>, session: u64 }
```

  A task started with `ListenerHandle::spawn` reads payloads from a channel and calls `frame_read`.

- [ ] **Step 6: Write its two tests.** `a_delivered_signal_reaches_the_stand_in_typed` moves from `hub.rs`
  to a scheme that records `Imported`: the frame of `Pinger.pinged` with `n: 9` is recorded as a signal
  whose `param::<u32>("n")` is `Some(9)`. The second goes through the real scheme and a connected
  topology: the same frame, sent to the reading task, reaches a component's `pinged(n: u32)` handler.

- [ ] **Step 7: Run** `cargo test` and
  `cargo clippy -p portalcraft --target wasm32-unknown-unknown -- -D warnings`. Expected: both pass.

- [ ] **Step 8: Decide.** The gate is passed if this works with the traits as Task 2 left them. If it needs
  a change to them, make it here, in `omicron.rs`, with a test, and run Tasks 8 and 9 again. Commit on
  `omicron-gate` (`Try a session point on omicron`), remove the worktree and keep the branch.

---

### Task 10: Write it up

**Files:**
- Modify: `CHANGELOG.md:6`, `README.md:18`, `Cargo.toml:12`, `objectspell/Cargo.toml:17`, `Cargo.lock`,
  `CONTRIBUTING.md`, `docs/concepts.md:81-84`, `docs/lifecycle.md:62-71`,
  `docs/proposals/runtime-error-reporting.md:5,12-18,40,77`
- Move: `docs/proposals/event-driven-internals.md` → `docs/design/2026-12-20-event-driven-internals.md`

**Interfaces:**
- Consumes: the medians from Task 8 and the gate's result from Task 9. The main session puts both in
  the implementer's brief.

- [ ] **Step 1: CHANGELOG, `## Unreleased`.** Say first that components written with the macros need no
  change. Then:
  - *Added:* `objectspell::omicron`; `Facts`, `Link`, `LinkSlot`; `EmitterCore::link_slot()`;
    `StateCore::routes()`.
  - *Changed:* `AnyState` has four sync methods in place of eight async ones, with the mapping from old
    to new. `StateCore::spawn_listener` takes a `Link`.
  - *Removed:* `Topology`; `EmitterCore::connect`; `StateCore::channels` and `declared_routes`;
    `AnyState::broadcast` and `connect_receiver`.
  - *Fixed:* the components of a rejected topology are freed. `disconnected` goes out even if the future
    of `connect()` was dropped. README links work on crates.io. The name is written `objectspell`
    everywhere.

- [ ] **Step 2: The design document.** Status: "Built in 0.3.0", with the medians and the gate's result in
  a few lines. Two corrections: a broadcast costs two new atomic loads, not one (the link slot's, and
  delivery's `OnceLock`); and `connect()` also waits for phase to close, so one `Notify` stays, with the
  reason from "What this plan adds to the spec". Links to `runtime-error-reporting.md` become
  `../proposals/runtime-error-reporting.md`.

- [ ] **Step 3: The other docs.** In `concepts.md` and `lifecycle.md`, `disconnected` goes out once the
  topology is silent; neither says any more that `connect()` emits it. In `runtime-error-reporting.md`:
  the table names `points/report.rs`, `signal.rs` and `listener.rs`; "both `eprintln!` sites" becomes
  the `Unrouted` moment; the version becomes 0.4.0 or later; the link follows the move. In CONTRIBUTING,
  add three sentences on where things live: one point per file, `scheme.rs` for the order, the design
  document for the reasons.

- [ ] **Step 4: The version.** `0.3.0` in `Cargo.toml`, `=0.3.0` for the macros, `"0.3"` in the README.
  The heading `## Unreleased` stays; the maintainer dates it when releasing.

- [ ] **Step 5: Run the full list, and commit** in two steps: `Document the event-driven internals`, then
  `Set the version to 0.3.0`.

- [ ] **Step 6: On the committed tree, run** `cargo publish --workspace --dry-run`, and
  `curl -sL -o /dev/null -w '%{http_code}'` on every link in the README. Expected: the dry run passes,
  and every link gives 200. If the dry run fails inside macro-generated code, `cargo clean` first:
  CONTRIBUTING says why.

## After Task 10

- [ ] The whole-branch review, from `2ce6ef1` to HEAD, against the spec and this plan.
- [ ] Fix what it finds. Measure again if library code changed.
- [ ] Delete this plan and commit: `Remove the implementation plan`.
- [ ] Hand over: what changed, the numbers, the gate's result, and every ruling made on the way. The
  maintainer pushes and releases.

## Verification

The work is done when all of this holds at once, on the last commit:

1. The full list is green, on stable and on 1.82, natively and for both wasm targets.
2. The tests from Task 1 pass unchanged: what 0.2.0 did, the rebuild does.
3. `simple` and `pipeline` print what they printed before Task 1, and `pubsub` ends on its own.
4. Every case in `results-0.3.0.txt` is inside its bar.
5. On `omicron-gate`, portalcraft-rs's integration tests pass against this branch.
6. `grep -rn "Topology" objectspell/src` finds only the private struct in `scheme.rs` and its uses.
