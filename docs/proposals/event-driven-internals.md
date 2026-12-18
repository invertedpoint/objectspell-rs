# Proposal: build the library's internals from events

## Status

Proposed. Not scheduled. Breaking only for code that implements `AnyState`, or drives
`EmitterCore` or `StateCore` by hand, so it would ship as 0.3.0. Components written with the
macros, and what their topologies do, stay the same. One public module is new,
`objectspell::omicron`: the small core that the internals are built on.

## Problem

objectspell lets a component declare what it sends and what it listens to, and never name its
peers. The library itself is not built that way. It is a set of procedures that know about each
other, and 0.2.0 made that plain:

- `Connector::connect` runs seven numbered steps that do five jobs: it collects facts about
  every component, checks the wiring, links emitters to queues, starts the listeners, and
  supervises shutdown.
- Those facts never change once `into_state()` has run: a component's name, the routes it sends,
  the receivers it has. Yet `connect()` and `validate` ask for them again and again through
  `AnyState`'s async methods, seven of the eight behind the component's lock. `emitter_name()`
  is asked three times per component.
- Counting for silence is one job spread over four files: `topology.rs`, `emitter.rs`,
  `state.rs` and `connector.rs`.
- The lifecycle is a state machine nobody named. It lives in five flags across three structs:
  `stopping` and `closed` in `Topology`, `lifecycle` in `EmitterCore`, and `is_stopped` and
  `connector_installed` in `StateCore`.
- `Topology::changed` takes over a dead listener's queue with `poll_fn` and a borrowed waker.
  `wake()` is called from four places so that the Connector checks again.
- `wiring::validate` nests loops over an async interface.

The library is small: about 870 lines of code without comments and tests. The problem is its
shape, not its size. No job can be read in one place, and each planned feature adds a step to
`connect()` and a flag to some struct. Runtime error reporting, for example, would add another
way for a listener to end, and a wind-down of its own.

## Goals

- Every internal job in its own *point*: one part of the library with one job. A point knows only
  the moments it reacts to and the ones it triggers, never another point. (A *moment* is a note
  the points pass each other, such as "a signal was handled".)
- One model inside and out: points talk the way components do, in one direction, wired in one
  place.
- `connect()` and `disconnect()` short enough to read at a glance.
- New behaviour, such as error reporting or tracing, added as one more point rather than one
  more step.
- The core, *omicron*, public and reusable, so that related libraries such as
  [portalcraft-rs](https://github.com/invertedpoint/portalcraft-rs) can build their own points on
  it.

## Non-goals

- Fewer lines. Expect about the same count: more named things, each of them smaller.
- Any change to what users write or what their topologies do. The three macros, `Connector`,
  `WiringError`, `Signal` and the `serde` encoders stay as they are.

## Anti-goals

The change has failed, even if every test passes, if:

- sending or handling a signal costs measurably more;
- the order that makes shutdown correct can no longer be read in one place;
- omicron needs a lifecycle of its own: tasks, queues, or objectspell's own runtime.

## Approaches considered

**How far the events reach.** Two options were weighed:

- *Where several parts react.* Events for lifecycle moments only, checks as plain functions over
  data, and per-signal counting as direct calls in one place.
- *One model everywhere.* Every internal step goes through omicron, including each signal's
  send and handle, and the checks.

The second was chosen, for one model inside and out. Its costs turned out smaller than they
looked. Static calls make the per-signal moments free (see "Each signal, before and after"),
and the checks fit in one reaction (see "How the checks react").

**Other patterns as the one model.** A pattern can be the one model only if it passes four
tests:

1. it covers every job: starting, checking, carrying signals, stopping and reporting;
2. it works the way components already do: each part says what it reacts to, talks one way, and
   one place lists them all;
3. it costs nothing per signal;
4. it needs no runtime of its own.

The first test is the choice above. The others are the second goal, and the first and third
anti-goals. Fifteen other patterns were weighed. Fourteen fail, each listed under the test it
fails most plainly:

- *Not every job:* pipes and filters and typestate (starting only), a supervisor (stopping only),
  and middleware (one signal's path only).
- *Not the way components work:* one store with one update function (Elm, Redux), reactive
  dataflow, a functional core with an imperative shell, a command bus, a blackboard, and an
  entity-component-system. Each shares data between parts, adds a second model beside signals,
  or has one function that knows every part.
- *Not free per signal:* subscriber lists filled at run time (option A below), and event
  sourcing.
- *A runtime of its own:* actors, which give each part a task and a mailbox, and a rule engine.

The fifteenth, statecharts, passes, because it is this design with a named state in each point.
Phase already is one.

**How omicron lets points react.** Three shapes were weighed:

- *A. Subscriber lists.* Each moment keeps a list of closures, filled once per `connect()`.
  This is the classic observer and the most flexible. But every signal pays an indirect call per
  subscriber, and every subscriber with state sits behind an `Arc`.
- *B. Trait impls and one scheme.* A point states what it reacts to as
  `impl On<Quiet, S> for Phase`. The *scheme* holds every point and lists in one file, for each
  moment, who reacts and in what order. The calls are static.
- *C. One enum and one match.* The smallest, and also static. But one `match` knows every point
  and every moment, and the points declare nothing.

B was chosen because it follows objectspell's own rules most closely:

- a point says what it reacts to next to its own code, as `impl X for Y` does;
- only one place knows the whole list, as `main.rs` does for components;
- moments go in one direction;
- and no signal pays for any of it.

**How a reaction names the scheme.** Two options were weighed:

- *By its type.* Every reaction takes objectspell's own `&Scheme`. Its first line is shorter, but
  no other library can use the traits, and testing a point takes the whole scheme.
- *As a type parameter.* A reaction takes any scheme `S` that can trigger the moments it needs:
  `impl<S: Trigger<Quiet>> On<Handled<'_>, S> for Ledger`.

The parameter was chosen. omicron then names nothing of objectspell's, so other libraries can use
it. A point can be tested alone, with a small scheme that records what it triggers. And a
reaction can trigger only the moments its first line names: anything else doesn't compile. The
cost is longer first lines, since delivery's reaction to `Emitted` names four moments. The calls
stay static, because objectspell always passes its own scheme.

**How the checks react.** Two options were weighed:

- *One moment for all.* One point, validation, reacts to `Collected`, which carries every
  component's facts, and runs its rules as plain functions, in order.
- *One moment per fact.* A census announces each component as `Joined`, then each receiver as
  `Listening`. Three rule points react to one fact at a time, and a verdict point keeps the first
  `Rejected`.

One moment for all was chosen: one point instead of five, and one moment instead of four. A rule
that sees one fact at a time has to keep notes on the earlier ones. With every fact at hand, a
rule is a plain function from facts to a mistake, or to none. The order that decides which mistake
is reported first is then written in one function, instead of being spread over the census, the
scheme's lists and the verdict. Three separate points on `Collected` would not do: each would
walk every receiver before the next one starts, and the first mistake reported would no longer be
the one 0.2.0 reports. It is still the one model, because the model says how points talk to each
other, not how a point does its own job.

Two more options were dropped early: an async core, and building on objectspell's own signals.
Either would need wiring and shutdown-by-silence before it could work, and those are exactly
the jobs the points exist to do. You can't set up a telephone exchange by phoning through it.

## Proposed change

### Two layers

- **Signals** are the product. Components *emit* them, and they travel between users' components
  through queues and listener tasks, as now.
- **Moments** are how the library's own points talk to each other. The library *triggers* them.
  They are synchronous, stay in one process, and users never see them. Sending a signal produces
  moments (`Sending`, `NotSent`), and so does handling one (`Handled`).

### omicron

omicron is the core that the points are built on, public as `objectspell::omicron`. This is all
of it:

```rust
/// A point's reaction to moment `M`. It may trigger more moments on `scheme`.
pub trait On<M, S> {
    fn on(&self, moment: &M, scheme: &S);
}

/// A scheme: it hands moment `M` to the points listed for it, in order.
pub trait Trigger<M> {
    fn trigger(&self, moment: M);
}
```

A point's first line says which moment it reacts to, and which moments it may trigger. It names
no scheme:

```rust
impl<S: Trigger<Quiet>> On<Handled<'_>, S> for Ledger {
    fn on(&self, moment: &Handled, scheme: &S) {
        if self.count(moment) {
            scheme.trigger(Quiet);
        }
    }
}
```

objectspell's scheme is the struct `Scheme`. It holds every point and implements `Trigger<M>`
once per moment. Each impl is that moment's list. The lists live in one file, the only place that
names every point:

```rust
impl Trigger<Accepted<'_>> for Scheme {
    fn trigger(&self, moment: Accepted) {
        self.delivery.on(&moment, self);  // 1. each emitter gets its queues
        self.lifecycle.on(&moment, self); // 2. `connected`, first in every queue
        self.listeners.on(&moment, self); // 3. only then do the listeners start
    }
}
```

A moment that nothing reacts to has an empty impl and compiles to nothing.

### Rules

1. **One direction.** A reaction returns nothing. To answer, a point triggers a moment back. This
   is the same rule objectspell gives components ("Signals are one-way",
   [limitations](../limitations.md)).
2. **Synchronous and depth-first.** A moment triggered inside a reaction is handled completely
   before the next point in the outer list runs.
3. **The scheme is the only wiring.** The order of a list is the order of the reactions, and the
   order that makes shutdown correct is written there.
4. **No reading across points.** A point keeps its own copy of what it needs, learned from
   moments: the ledger keeps its own `stopping`, delivery its own `closed`. That is how
   components work too, and it means each point can be tested by feeding it moments. One shared
   phase that both could read was weighed and dropped: it would be a second way for points to
   learn things, beside moments. There is one exception, at the boundary: `connect()` and
   `validate()` read validation's verdict, and `connect()` waits for the listeners, because both
   have to return a value.
5. **No lock held while triggering.** A nested reaction may need the same lock.
6. **Reactions to `ListenerDied` must not panic.** They run while a thread is unwinding.
7. **Loops must end.** A moment that leads back to itself recurses until something stops it, and
   a loop that nothing stops overflows the stack. objectspell has one loop: `Emitted` can lead to
   `NotSent`, then `Quiet`, then `Closed`, and to `Emitted` again. Phase ends it, because it
   changes only once.

### omicron for other libraries

omicron is public, as `objectspell::omicron`, for portalcraft-rs and other related libraries. It
holds the two traits, and in its docs the rules, worded for any library: all but rule 6, which is
about objectspell's `ListenerDied`. The scheme, the points and the moments are objectspell's own,
and private. Another library writes its own.

omicron is tested on its own, with no components and no Tokio:

- unit tests in `omicron.rs`, on a tiny scheme, check that a list runs in its order, that a
  moment triggered inside a reaction finishes before the next point in the list runs, and that a
  point can be tested alone, with a scheme that only records what it triggers;
- a `compile_fail` doc test has a point trigger a moment that its first line doesn't name.

The module docs carry the example, so docs.rs shows it and `cargo test` runs it: a turnstile with
two points. The counter counts each `Passed` and triggers `Full` once the room is full, and the
log writes down both. The repository's `examples/` are about components, so the docs are the
better home.

### Moments and who reacts

**Checking and starting.** `connect()` triggers two moments. The first checks. The second starts,
and comes only after a clean verdict, so a rejected topology starts nothing.

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `Collected { components }` | `connect()` or `validate()` | validation runs its rules and keeps the first mistake |
| `Accepted { components }` | `connect()`, only after a clean verdict | delivery gives each emitter the queues of the components that listen to its name, and each component its link; lifecycle queues `connected`; listeners start each listener |

Validation checks the names first. Then it goes through the receivers, components in order and
channels sorted, and checks that each one's channel exists and that it handles every route. That
is the order 0.2.0 checks in, so the first mistake reported is the same.

`Accepted`'s list is the order of starting. `connected` goes into every queue once the queues are
linked, or it would reach nobody, and before any listener starts. Otherwise a listener could
answer `connected` while copies of it were still being queued, and the answer would reach some
queues first.

**Each signal:**

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `Emitted { from, signal }` | an emitter (`EmitterCore::broadcast`); lifecycle, for the Connector's three signals | delivery |
| `Sending { from, copies }` | delivery, before the first copy | ledger counts them |
| `Sent { signal }` | delivery, after each copy | none (in tests, the pause hook) |
| `NotSent { from }` | delivery, when a queue is gone | ledger takes one back |
| `Refused { signal }` | delivery, after `Closed`, unless the signal is the Connector's | report prints the stderr line |
| `Handled { listener, queue }` | a listener, once a signal's handlers return; drain, for each signal left in a dead queue | ledger counts it |
| `Unrouted { signal }` | a listener, for a signal no handler takes | report prints the stderr line |
| `ListenerDied { listener, queue, in_hand }` | a listener's guard, while unwinding | ledger counts the signal in hand; drain takes the queue |

**Stopping:**

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `StopAsked` | `disconnect()` | phase |
| `Stopping` | phase, the first time only | lifecycle sends `disconnecting`; ledger notes that it is stopping and checks for silence |
| `Quiet` | ledger, once stopping and every count matches | phase |
| `Closed` | phase, the first time only | delivery refuses all signals but the Connector's from now on; lifecycle sends `disconnected` |

### The points

| Point | Holds | Reacts to | Triggers |
|---|---|---|---|
| validation | the first mistake | `Collected` | nothing |
| delivery | each emitter's queues; its own `closed` | `Accepted`, `Emitted`, `Closed` | `Sending`, `Sent`, `NotSent`, `Refused` |
| lifecycle | nothing | `Accepted`, `Stopping`, `Closed` | `Emitted`, for the Connector's three signals |
| listeners | the started listeners | `Accepted` | nothing |
| ledger | sent and handled counts, one each per component, each on its own cache line; its own `stopping` | `Sending`, `NotSent`, `Handled`, `ListenerDied`, `Stopping` | `Quiet` |
| phase | running, stopping or closed | `StopAsked`, `Quiet` | `Stopping`, `Closed` |
| drain | nothing; one task per dead queue, started with `ListenerHandle::spawn` so that it also runs in browsers | `ListenerDied` | `Handled` |
| report | nothing | `Refused`, `Unrouted` | nothing |

Signals still stop the listeners: the built-in `Connector` receiver ends each listener on
`disconnected`, as it does now. That part was already event-driven.

### connect(), validate() and disconnect()

```rust
pub async fn connect<C: Connectable>(self, components: C) -> Result<(), WiringError> {
    let components = /* the Connector first, then each of `components`, as states */;
    let topology = Topology::new(&components);
    topology.trigger(Collected { components: &components }); // check
    if let Some(mistake) = topology.verdict() {
        return Err(mistake);
    }
    topology.trigger(Accepted { components: &components }); // link, queue `connected`, start
    topology.finished().await; // every listener, after `disconnected`
    Ok(())
}

pub async fn validate(states: &[&dyn AnyState]) -> Result<(), WiringError> {
    let topology = Topology::new(states);
    topology.trigger(Collected { components: states });
    topology.verdict().map_or(Ok(()), Err)
}

pub async fn disconnect(&self) {
    if let Some(topology) = self.emitter_core.topology() {
        topology.trigger(StopAsked);
    }
}
```

### What gets simpler

- **The waiting loop and `Topology::changed` go.** Silence is checked inline, at the moments
  that can cause it: `Handled` when its queue is empty, `NotSent`, `ListenerDied` and
  `Stopping`. Nothing has to wake a waiter, so `Notify` and `wake()` go too.
- **A dead listener's queue gets a plain loop.** Drain spawns a task that receives what is left
  in the queue and triggers `Handled` for each signal. Tokio's `recv()` on a closed queue returns
  `None` only once no send is still under way: an unbounded send counts itself before it pushes,
  and `Rx::recv` returns `None` only when `rx_closed && semaphore.is_idle()`. That is the case
  `changed()` handles today with `poll_fn` and a borrowed waker. The two unit tests that cover it
  move to drain.
- **Five flags become one phase**, plus the two copies that rule 4 asks for:
  - `lifecycle` goes, because the Connector is always the first component, so delivery knows
    its signals by index;
  - `connector_installed` and `StateCore::declared` go, because `into_state()` takes the
    declared routes before it adds the built-in receiver, and the channels listened to after.
- **Nothing locks at start.** A component's facts are fixed when `into_state()` runs. Its
  emitter gets its link once, through a cell it shares with the generated wrapper. Its
  listener's queue and dispatchers are taken out once. Nothing is awaited between `Collected`
  and the listeners starting.
- **`validate` loses its nested loops.** Its rules become plain functions of the facts, which
  validation runs in order, in one place. They keep no notes, so a test calls one with a few
  facts written by hand.
- **The three `eprintln!` sites become moments.** Report prints the same lines as today. The
  [runtime error reporting](runtime-error-reporting.md) proposal would then add a point, not a
  new code path.

What stays hard is the problem itself. The argument that silence is real now lives in the
ledger and in the order of `Stopping`, and the dead queue lives in drain.

### Each signal, before and after

The atomic operations are the same, in the same order, and every call is static.

- **Sending.** Today the emitter checks `closed` and `lifecycle`, adds the copies to its count,
  sends each copy, and takes one back for a dead queue. After the change the emitter only
  triggers `Emitted`, and delivery does the same steps through `Sending`, `NotSent` or `Refused`.
- **Handling.** Today the listener adds one to its count once the handlers return, and wakes the
  Connector if its queue ran dry while stopping. After the change it triggers `Handled`, and the
  ledger counts and checks.

The ledger keeps one count per component for sending and one for handling, in lists fixed when
the topology is created. Components counting at the same time still never share a cache line.

### Public changes (0.3.0)

- **`objectspell::omicron`** is new: the traits `On` and `Trigger`, and the rules in its docs. The
  scheme, the points and the moments stay private. From 0.3.0, changing the two traits takes a
  breaking release.
- **`AnyState`** gets four synchronous methods in place of eight async ones: the component's
  facts, its queue, its link, and starting its listener. It no longer needs `async_trait`.
- **`Facts`** is new, and public because `AnyState` returns it. It holds four things:
  - the component's name;
  - the routes it sends;
  - the channels it listens to: everything its receivers take, the built-in receiver and any
    generic ones included. Delivery wires by this, as `channels()` does in 0.2.0.
  - the routes declared on each channel: only what was written for it. Validation checks this,
    as `declared_routes()` does in 0.2.0.

  The two sets differ on purpose. portalcraft's Portal listens to every exportable channel
  through generic receivers, but only what an application wrote on it is checked. One set would
  break either its exports or its checks.
- **`EmitterCore`** loses `connect`, because its queues now live in delivery. `broadcast` keeps
  its signature.
- **`StateCore`** loses `channels` and `declared_routes`. `spawn_listener` keeps its shape.
- **`Topology`** stays the public, opaque handle. It now wraps the scheme.
- **[portalcraft-rs](https://github.com/invertedpoint/portalcraft-rs)** moves `StandIn` and
  `PortalState` to the new `AnyState`, and its `Injector` takes a link instead of calling
  `connect`.
- **`wiring::validate`** keeps its signature, `async` included. It now triggers `Collected` on a
  topology of its own and reads the verdict, so it checks and never starts anything. The first
  mistake it reports stays the one 0.2.0 reports.

### What must hold

Each row is a property 0.2.0 has, the place it lives after the change, and the test that checks
it. Every row's test exists already, except the last.

| Property | Where it lives after | Checked by |
|---|---|---|
| `connected` is first in every queue | `Accepted`'s list: delivery, lifecycle, then listeners | `ordering.rs`; the unit test `lifecycle_signals_keep_their_place` |
| `disconnected` is last, and comes after silence | `Closed` comes only from `Quiet`; delivery closes before lifecycle sends | `draining.rs`, `shutdown.rs` |
| A broadcast is never half counted | `Sending` before the first copy | `lifecycle_signals_keep_their_place`, its pause hook now reacting to `Sent` |
| What a handler emits is counted before its own signal | `Handled` after the handlers return | `draining.rs` |
| A dead listener does not hold up shutdown | `ListenerDied`: ledger, then drain | `panics.rs`; the two dead-queue unit tests, moved to drain |
| `disconnecting` comes once | phase | `disconnecting_comes_once` |
| A rejected topology starts nothing | `connect()` triggers `Accepted` only after a clean verdict | `a_rejected_topology_starts_nothing` |
| The first mistake reported is the one 0.2.0 reports | the order of validation's rules: names, then receiver by receiver | new: one topology with two mistakes |

### What to measure

Time 0.2.0 and the rebuild with the benchmark that measured 0.2.0 (`objectspell-bench`,
unpublished). Its cases use only the macros and `Connector`, so they run on both versions
unchanged:

| Job | Case |
|---|---|
| Passing a signal along | an assembly line: 8 stages, 10,000 signals |
| One to many | a broadcast: 1 sender, 8 listeners, 10,000 signals |
| Many to one | a crowd: 8 senders into 1 component, 10,000 signals each |
| Stopping | from `disconnect()` until `connect()` returns, with 10 and with 100 components |
| Starting (new) | from calling `connect()` until the last `connected` handler runs, with 10 and with 100 components |

Run every case on both versions in two rounds, the second in reverse order. Time starting and
stopping over about 100 runs each. They are short: with 15 runs, the same build's stopping time
moved by half between rounds, and with about 100, by about 2% at most.

The rebuild passes if:

- each signal case stays within the run-to-run noise: on the 0.2.0 benchmark, the same build
  moved by up to about 5% between rounds;
- starting and stopping are no slower.

## Left to the builder

- File names. Those used above are working names.
- Where a component's facts come from: from the dispatchers registered before the built-in
  receiver, or from `DispatcherRegistration` carrying its routes, as `EmitterRegistration`
  already does.
- How a component's index reaches its emitter and its listener, as long as it stays inside the
  opaque `Topology`.
- How a point keeps the scheme after its reaction returns, as delivery's links and drain's task
  must: `on` only lends it. The moment can carry the handle, or the scheme can be cheap to clone,
  with `Clone` in the point's bound. Neither changes omicron.
- Whether `Topology::new` stays public for tests.

## Not in scope

- Runtime error reporting itself. Report is where it would plug in.
- Rebuilding portalcraft-rs on omicron. That would be a proposal of its own.
- Optional no-op handlers, transports, and backpressure.

## Open questions

- Validation has every fact at hand, so it could report every mistake as easily as the first.
  Should `connect()` do so? The [runtime error reporting](runtime-error-reporting.md) proposal
  asks the same about runtime failures.
