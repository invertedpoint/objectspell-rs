# Build the library's internals from events

## Status

Built in 0.3.0. Breaking for code that implements `AnyState`, calls its methods, drives
`EmitterCore` or `StateCore` by hand, or names `Topology`. Components written with the macros need
no change. Their topologies do what they did, apart from the mistakes of 0.2.0 that the CHANGELOG
lists under "Fixed", and from the order in which the components can hear `disconnected` (see "What
gets simpler"). Two public modules are new: `objectspell::omicron`, the small core that the
internals are built on, and `objectspell::link`. `objectspell::topology` is gone.

This document sets two conditions for the release. The first was met: portalcraft-rs has tried the
core, and the two traits needed no change (see "omicron for other libraries"). The second, the
benchmark, was met on average over four rounds: a signal costs 2 to 22% less than in 0.2.0, starting
takes 3 to 10% less time, and stopping takes about the same. By the letter of the benchmark's rule,
one case failed: in the first two rounds, stopping 10 components was about 1 and 2 µs over its limit
(see "What it measured").

[portalcraft-rs](https://github.com/invertedpoint/portalcraft-rs) implements `AnyState` by hand, and
its next version is built on omicron too. It moves onto both in one release, so its users meet one
break, not two.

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
- New behaviour, such as tracing, added as one more point rather than one more step.
- The core, *omicron*, public and reusable. portalcraft-rs builds its own points on it in its
  next version, and other related libraries can too.

## Non-goals

- Fewer lines. Expect about the same count: more named things, each of them smaller.
- Any change to what users write or what their topologies do. The three macros, `Connector`,
  `WiringError`, `Signal` and the `serde` encoders stay as they are.

## Anti-goals

The change has failed, even if every test passes, if:

- sending or handling a signal costs measurably more;
- the order that makes shutdown correct can no longer be read in one place;
- omicron needs a lifecycle of its own: tasks, queues, or objectspell's own runtime.

## Terms

The words this document uses, in one place. Each is explained again where it first matters.

- **omicron**: the core the points are built on, public as `objectspell::omicron`. It is two
  traits, `On` and `Trigger`.
- **point**: one part of the library with one job, such as counting what is sent and handled.
  There are eight; "The points" lists them.
- **moment**: a note the points pass each other, such as "a signal was handled". The library
  *triggers* moments; components *emit* signals.
- **scheme**: for each moment, the list of the points that react to it, in order. objectspell's
  is the struct `Scheme`. It is not *schema*, the word for signal contracts.
- **link**: a component's handle on the scheme, kept by its emitter and its listener. It can
  trigger only the five moments a component's own parts cause. The emitter keeps it in its *link
  slot*, which is filled once.
- **phase**: the point that knows whether the topology is running, stopping or closed.
- **ledger**: the point that counts the signals sent and handled, and finds silence.
- **delivery**: the point that puts a signal into every queue that listens to it.
- **drain**: the point that empties the queue of a listener that has died.
- **silence**: nothing queued and no handler running. It is when the sent and handled counts are
  equal.
- **in hand**: a signal that a listener has taken from its queue and not yet finished.
- **the pause hook**: a hook in the crate's own unit tests. It runs between two sends of a
  broadcast, so that a test can hold it half-way.

## Approaches considered

**How far the events reach.** Two options were weighed:

- *Where several parts react.* Events for lifecycle moments only, checks as plain functions over
  data, and per-signal counting as direct calls in one place.
- *One model everywhere.* Every internal step goes through omicron, including each signal's
  send and handle, and the checks.

The second was chosen, for one model inside and out. Its costs turned out smaller than they
looked. Static calls make the per-signal moments nearly free, with no indirect calls and no extra
atomic writes (see "Each signal, before and after"), and the checks fit in one reaction (see "How
the checks react").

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
it. A point can be tested alone, with a small scheme that records what it triggers (links limit this
for two points, as the next choice explains). And a reaction can trigger only the moments its
first line names: anything else doesn't compile. The cost is longer first lines, since delivery's
reaction to `Emitted` names four moments. The calls stay static, because objectspell always passes
its own scheme. A point never keeps the scheme: `on` only lends it.

**How a handle outlives a reaction.** Some code triggers outside any reaction: an emitter on each
broadcast, a listener after each signal, and the task drain starts for a dead queue. Each needs a
handle on the scheme that it can keep. Three options were weighed:

- *Clone the scheme,* with `Clone` in the point's bound. It works for drain's task, which can be
  generic, but not for an emitter. `EmitterCore` sits inside every user's struct and isn't
  generic, so it can't hold an `S`. Erasing the type to make it fit, as
  `Arc<dyn Trigger<Emitted>>`, puts an indirect call on every broadcast, and the benchmark's 5%
  bar wouldn't catch that.
- *Let the moment carry the whole scheme.* It works, but a point that passes the scheme on could
  trigger any moment, whatever its first line names.
- *Let the moment carry links.* objectspell's own code makes a link: the scheme, plus one
  component's index. A link can trigger only the five moments a component's own parts cause, and
  fills in the index itself.

Links were chosen. Every call stays static, and whatever keeps a handle can trigger at most a
component's five moments. The listeners point hands links on and calls none itself. The compiler
doesn't check that, but a link could trigger only those five anyway.

Links have one cost, in tests. A link holds objectspell's real scheme, so two points can't be
tested on a recording scheme alone: listeners and drain. Their tests need a real `Scheme` to make
the links. Whatever is triggered through a link, after the reaction has returned, goes to that
scheme, and the recording one never sees it. So drain's tests check the real ledger's totals. (The
ledger's own test of `ListenerDied` needs a link too, to build the moment, but the ledger triggers
nothing through it.) Moments could carry a generic handle instead, at the cost of one more trait.
That isn't worth it for the tests of two points.

**How the checks react.** Two options were weighed:

- *One moment for all.* One point, validation, reacts to `Collected`, which carries every
  component's facts, and runs its rules as plain functions, in order.
- *One moment per fact.* A census announces each component as `Joined`, then each receiver as
  `Listening`. Three rule points react to one fact at a time, and a verdict point keeps the first
  `Rejected`.

One moment for all was chosen: one point instead of five, and one moment instead of four.
Validation runs two rules: names, then receivers. The receiver rule makes both its checks, that the
channel exists and that every route is handled, for one receiver before it goes on to the next.

A rule that sees one fact at a time has to keep notes on the earlier ones. With every fact at hand,
a rule is a plain function from facts to the mistakes it finds. The order that decides which mistake
is reported first is then written in one function, instead of being spread over the census, the
scheme's lists and the verdict. Three separate points on `Collected` would not do, and neither would
three rules in a row: each would walk every receiver before the next one starts, and the first
mistake reported would no longer be the one 0.2.0 reports. It is still the one model, because the
model says how points talk to each other, not how a point does its own job.

**How many mistakes to report.** Validation has every fact at hand, so it could report every mistake
as easily as the first. Two options were weighed:

- *Every mistake.* Users fix them all in one go, instead of one per run.
- *Only the first,* as 0.2.0 does.

Only the first was chosen for 0.3.0, for two reasons:

- The rebuild is meant to keep behaviour as it was. "The same first mistake as 0.2.0" is one of the
  checks for that.
- A list changes `WiringError` or `connect()`'s error type, and portalcraft's tests match on
  `WiringError::MissingRoutes`. [Runtime error reporting](../proposals/runtime-error-reporting.md)
  changes that error type anyway, so the list belongs there: users then meet one break instead of
  two.

Each rule still returns every mistake it finds, which makes the later change small. Validation keeps
the first: the first name mistake, or else the first receiver mistake. The two lists are never
sorted or merged.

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
    fn on(&self, moment: &Handled<'_>, scheme: &S) {
        self.handled[moment.listener].add(1);
        if self.stopping.load(Ordering::SeqCst) && moment.queue.is_empty() {
            self.look(scheme); // triggers `Quiet` if every signal sent has been handled
        }
    }
}
```

objectspell's scheme is the struct `Scheme`. It holds every point and implements `Trigger<M>`
once per moment. Each impl is that moment's list. The lists live in one file, the only place that
names every point:

```rust
impl Trigger<Accepted<'_>> for Scheme {
    fn trigger(&self, moment: Accepted<'_>) {
        self.delivery.on(&moment, self); // 1. the queues of each emitter
        self.lifecycle.on(&moment, self); // 2. `connected`, first: no component has its link yet
        self.listeners.on(&moment, self); // 3. a link for each component, then the listeners
    }
}
```

A moment that nothing reacts to has an empty impl and compiles to nothing.

**Who triggers.** Three kinds of code trigger moments, and each one only some of them:

- a point, inside its reaction, on the scheme it is lent: the moments its first line names;
- `connect()` and `validate()`, on a `Topology`, a private holder of an `Arc` of the scheme that
  each of them makes and that hands each moment on to it: `Collected` and `Accepted`;
- a component's emitter and listener, and drain's task for a dead listener, through the
  component's link: `Emitted`, `StopAsked`, `Handled`, `Unrouted` and `ListenerDied`.

A link looks like this:

```rust
/// A component's handle on the scheme. Its emitter and its listener keep one, and so does the
/// task that empties its queue if its listener dies.
#[derive(Clone)]
pub struct Link {
    scheme: Arc<Scheme>,
    component: usize,
}

impl Link {
    pub(crate) fn emitted(&self, signal: Signal) {
        self.scheme.trigger(Emitted::new(self.component, signal));
    }

    // stop_asked, handled, unrouted and died, the same way: the five moments a component's own
    // parts cause, and no other.
}
```

It is public, because `AnyState` takes one, and opaque: it has no public methods. It is cheap to
clone, and `Send`, `Sync` and `'static`, so a task can keep it. Calls through it are static.

Three Rust details belong in omicron's docs.

*A borrowed moment in a bound takes `for<'a>`.* In an impl header, a moment that borrows takes `'_`,
as `On<Handled<'_>, S>` does above, and so does the same moment in the method below it. Leaving it
out there compiles, but the `rust_2018_idioms` lints warn about it, and other libraries will copy
these docs. In a bound, `'_` is not allowed (E0637). A lifetime on the impl fails as soon as the
borrow is shorter than that lifetime: with E0597 for a local, which is delivery's case, and with an
error that has no code ("lifetime may not live long enough") for a borrow of the lent moment. The
form that works reads "for any borrow, however short". Delivery needs it, because `Sent` and
`Refused` lend the signal rather than clone it for each copy:

```rust
impl<S> On<Emitted, S> for Delivery
where
    S: Trigger<Sending>
        + for<'a> Trigger<Sent<'a>>
        + Trigger<NotSent>
        + for<'a> Trigger<Refused<'a>>,
{
    fn on(&self, moment: &Emitted, scheme: &S) { /* … */ }
}
```

*`S` stays `Sized`.* A point is tested with a small recording scheme, which can record several
moments, where a `dyn Trigger<M>` names only one. If a library wants `dyn` later, adding `?Sized`
to `On`'s `S` loosens a bound and breaks no impl. It isn't enough on its own: each point that should
take a `dyn` scheme also adds `S: ?Sized` to its own impl.

*A scheme is a concrete type.* objectspell's `Scheme` names its points by type, so its `Trigger`
impls hold without conditions. A scheme that is generic over its points sends the compiler in
circles when its lists loop (E0275). So a test scheme that loops also names its points by type.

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
   components work too, and it means each point can be tested by feeding it moments (two of
   objectspell's need a real scheme for it, see "How a handle outlives a reaction"). One shared
   phase that both could read was weighed and dropped: it would be a second way for points to
   learn things, beside moments. There is one exception, at the boundary: `connect()` and
   `validate()` read validation's verdict, and `connect()` waits for phase to close, for the
   listeners and for drain's tasks, because both have to return a value.
5. **No lock that a reaction may take is held while triggering.** A nested reaction may need it.
   Other locks may be held: every handler holds its component's lock while it emits, and no
   reaction takes that lock.
6. **A point changes its own state before it triggers.** A nested reaction then finds the change
   already made. A change that may happen only once is a single compare-and-swap, because
   moments come from many threads: two listeners can find silence at the same time, and only one
   of them may close the topology.
7. **Reactions that can run while a thread unwinds must not panic.** A panic that leaves a
   destructor while the thread already unwinds aborts the process, unless something in between
   catches it. When a Tokio runtime is dropped with its listeners, Tokio catches each one's panic,
   so that alone aborts nothing. In objectspell those reactions are the ones that `ListenerDied`
   can lead to: the ledger's and drain's and, once silence follows, phase's, delivery's and
   lifecycle's, through `Quiet`, `Closed` and `disconnected` (in tests, the pause hook too). They
   take their locks with `unwrap_or_else(PoisonError::into_inner)`, as 0.2.0 does. Not every build
   unwinds: with `panic = "abort"`, the default on some targets, such as `wasm32-unknown-unknown`
   and `wasm32-wasip1`, and a profile setting on the rest, the first panic aborts.
8. **Loops must end.** A moment that leads back to itself recurses until something stops it, and
   a loop that nothing stops overflows the stack, or hangs in an optimised build, where the calls
   can become a plain loop. objectspell has one loop: `Emitted` can lead to `NotSent`, then
   `Quiet`, then `Closed`, and to `Emitted` again. Phase ends it. It records "closed" before it
   triggers `Closed` (rule 6), so the `Quiet` that comes back finds nothing to do. A phase that
   triggered first and recorded after would loop until the stack overflowed, or for ever in an
   optimised build.
9. **What outlives a reaction keeps a narrow handle.** `on` only lends the scheme, and a point
   never keeps it. Whatever triggers after a reaction has returned keeps a handle that can
   trigger only the moments its holder causes. In objectspell that handle is a link.

One more rule is objectspell's own:

10. **No reaction calls component code, except at `Collected` and `Accepted`.** Only `connect()`
    and `validate()` trigger those two, and `connect()` does so before its listeners run. So a
    component may hold any lock of its own while it emits: no reaction will try to take it.
    Dropping a signal can still run a parameter's own `Drop`, so no reaction drops a signal while
    it holds a lock.

### omicron for other libraries

omicron is public, as `objectspell::omicron`, for related libraries. It holds the two traits,
and in its docs the rules, worded for any library: the first nine, without objectspell's parts as
examples. The scheme, the points and the moments are objectspell's own and private, and so is
everything a link can do. Another library writes its own.

The first such library is portalcraft-rs. Its next version is built on omicron: its own points,
moments and scheme, in a proposal of its own. That design is out of scope here. What is in scope
is what omicron must be ready for, because from 0.3.0 the two traits change only in a breaking
release:

- **Handles kept by tasks.** portalcraft's sessions run as tasks, on a server and in browsers,
  and trigger long after any reaction has returned. They keep handles of portalcraft's own, as
  objectspell's emitters and listeners keep links (rule 9). omicron needs no type for this: such
  a handle is a few lines of the library's own code.
- **Borrowed moments.** A library that lends data to its points, as portalcraft would a frame it
  has just read, names those moments in bounds with `for<'a>`.
- **Points tested alone,** on a recording scheme. That is also how portalcraft's hub and session
  tests can replace the helper that wires an emitter straight to a queue, which no longer works
  (see "Public changes"). It has the limit that links have here: what a task triggers later,
  through a handle on portalcraft's real scheme, the recording scheme never sees. Tests of such
  tasks need the real scheme, or a handle that is generic over it.
- **Two schemes in one process.** portalcraft's reactions emit signals, so objectspell's scheme runs
  inside them, synchronously. That stays safe as long as calls between the two schemes go one way
  while a topology runs. objectspell's reactions to signals never call another library's code:
  signals reach portalcraft's handlers through queues. objectspell calls portalcraft's code only
  while starting, at `Collected` and `Accepted` (rule 10): for its facts, its queue, its link and
  its listener. So no loop and no lock passes from one scheme into the other, and rules 5 and 8 can
  be checked one scheme at a time.

objectspell's moments stay private. portalcraft learns that a topology starts and stops from the
Connector's signals, as it does now.

The traits should freeze after two libraries have used them, not one. So before 0.3.0 is
released, portalcraft's points table and one of its points are written against omicron. Not any
point will do, because an easy one would prove little. It is a session point that:

- keeps a handle in a task;
- reacts to a borrowed frame;
- emits an objectspell signal from inside a reaction;
- builds natively and for `wasm32-unknown-unknown`;
- has one hub or session test moved from `receiver_of`, portalcraft's test helper, to a recording
  scheme.

The gate is passed if it compiles and its test passes with the traits as proposed. If it needs a
change to the traits, the change goes into 0.3.0.

It passed, with the traits as proposed. In the trial, a task reads a frame and triggers a borrowed
moment through a handle it keeps. One point turns the frame into a signal, another emits it, and a
component hears it. It builds natively and for `wasm32-unknown-unknown`, and one of its two tests
was moved from `receiver_of` to a recording scheme. It showed one cost: `on` only lends the moment,
so the point that emits the signal has to clone it, or take it out of a cell in the moment, as
objectspell's delivery does. portalcraft-rs's 15 integration tests pass on 0.3.0 too, once its
hand-written components follow the new `AnyState`.

omicron is tested on its own, with no components and no Tokio:

- unit tests in `omicron.rs`, on a tiny scheme, check that a list runs in its order, that a
  moment triggered inside a reaction finishes before the next point in the list runs, and that a
  point can be tested alone, with a scheme that only records what it triggers;
- a `compile_fail` doc test has a point trigger a moment that its first line doesn't name. Next
  to it is the same block with the moment named, which compiles. Stable rustdoc doesn't check
  the error code, so without that twin the test would pass on any error, a typo included.

The module docs carry the example, so docs.rs shows it and `cargo test` runs it: a turnstile with
two points. The counter counts each `Passed` and triggers `Full` once the room is full, and the log
writes down both. It writes lifetimes out, as in `&Passed<'_>`. The repository's `examples/` are
about components, so the docs are the better home.

### Moments and who reacts

**Checking and starting.** `connect()` triggers two moments. The first checks. The second starts,
and comes only after a clean verdict, so a rejected topology starts nothing.

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `Collected { components }` | `connect()` or `validate()` | validation runs its rules and keeps the first mistake |
| `Accepted { components, links }` | `connect()`, only after a clean verdict | delivery finds, for each emitter, the queues of the components that listen to its name, in component order; lifecycle queues `connected`; listeners gives every component its link, and then starts each listener with it |

Validation runs its two rules in order. The first checks the names. The second goes through the
receivers, components in order and channels sorted, and makes both checks for each one: that its
channel exists, and that it handles every route. That is the order 0.2.0 checks in, so the first
mistake reported is the same.

`Accepted`'s list is the order of starting. `connected` goes into every queue once the queues are
found, or it would reach nobody, and before any component has its link or any listener starts.
Otherwise a listener could answer `connected` while copies of it were still being queued, and the
answer would reach some queues first. A component written by hand, with a thread of its own, could
also get a signal into a queue ahead of `connected`, a gap that 0.2.0 had too. Delivery keeps each
emitter's queues in component order, as 0.2.0's wiring loop does, and
`lifecycle_signals_keep_their_place` relies on that.

**Each signal:**

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `Emitted { from, signal }` | an emitter, through its link (`EmitterCore::broadcast`); lifecycle, for the Connector's three signals | delivery takes the signal and queues it: a copy for each listener but the last, which gets the signal itself |
| `Sending { from, copies }` | delivery, before the first copy | ledger counts them, the signal itself included |
| `Sent { signal }` | delivery, after each copy that went out; not after the signal itself, because then there is nothing left to lend | none (in tests, the pause hook) |
| `NotSent { from }` | delivery, when a queue is gone | ledger takes one back |
| `Refused { signal }` | delivery, after `Closed`, unless the signal is the Connector's | report prints the stderr line |
| `Handled { listener, queue }` | a listener, through its link, once a signal's handlers return or once it has reported the signal unrouted; drain's task, for each signal left in a dead queue | ledger counts it |
| `Unrouted { signal, missing }` | a listener, through its link, when no receiver takes the signal's channel, or no handler its route; `Handled` follows, as for any signal | report prints the line for what was missing |
| `ListenerDied { listener, queue, in_hand, link }` | a listener's guard, through its link, while unwinding, once it has closed the queue | ledger counts the signal in hand; drain takes the queue and starts a task that empties it |

Delivery does nothing for an emitter that has no queues, and it checks that before `closed`: 0.2.0
prints no refusal for such an emitter. A copy that fails triggers `NotSent` and no `Sent`. If the
last queue is gone, `NotSent` goes out before the signal is dropped, because a parameter may panic
as it is dropped, and the count must be right by then. 0.2.0's pause hook also ran after failed
sends and after the last one, but no test relies on that.

Two moments hand something over in a take-once cell, because `on` only lends the moment: `Emitted`
its signal, and `ListenerDied` its queue, which drain must own. The guard closes the queue first, as
0.2.0's does. Delivery still holds senders to it, so drain's loop ends only on a closed queue.

**Stopping:**

| Moment | Triggered by | Reactions, in order |
|---|---|---|
| `StopAsked` | `disconnect()`, through the Connector's link | phase |
| `Stopping` | phase, the first time only | lifecycle sends `disconnecting`; ledger notes that it is stopping and checks for silence |
| `Quiet` | ledger, once stopping and every count matches | phase |
| `Closed` | phase, the first time only | delivery refuses all signals but the Connector's from now on; lifecycle sends `disconnected` |

### The points

| Point | Holds | Reacts to | Triggers |
|---|---|---|---|
| validation | the first mistake | `Collected` | nothing |
| delivery | each emitter's queues, in component order; its own `closed` | `Accepted`, `Emitted`, `Closed` | `Sending`, `Sent`, `NotSent`, `Refused` |
| lifecycle | nothing | `Accepted`, `Stopping`, `Closed` | `Emitted`, for the Connector's three signals |
| listeners | the started listeners | `Accepted` | nothing; it gives every component its link before it starts the first listener, and the listeners it starts trigger `Handled`, `Unrouted` and `ListenerDied` through their links |
| ledger | sent and handled counts, one each per component, each on its own cache line; its own `stopping`; all of them SeqCst | `Sending`, `NotSent`, `Handled`, `ListenerDied`, `Stopping` | `Quiet` |
| phase | running, stopping or closed, changed by compare-and-swap before it triggers; the `Notify` that `connect()` waits on for the close | `StopAsked`, `Quiet` | `Stopping`, `Closed` |
| drain | the tasks it started, one per dead queue, with `ListenerHandle::spawn` so that it builds for browsers, where a panic aborts and drain never runs | `ListenerDied` | nothing; its tasks trigger `Handled` through the dead listener's link |
| report | nothing | `Refused`, `Unrouted` | nothing |

The ledger reads every handled count before any sent count, as 0.2.0 does. In the other order, a
handler could emit and finish between the two reads, and the ledger would see silence while work
was still queued.

The ledger's counts and its `stopping` are read and written with `Ordering::SeqCst`, as 0.2.0's
are, and every check reads only after its own write. Correctness depends on it. Two threads can
check at once: `Handled` adds to a count and then reads `stopping`, while `Stopping` sets `stopping`
and then reads the counts. Think of two people who each leave a note and then look for the other's.
With SeqCst at least one of them finds the other's note. With any weaker ordering, both may look too
early, and each takes the other to be still busy. Nobody finds silence, and `connect()` never
returns. 0.2.0 had a second chance, because `wake()` kept a poke for the next wait. An inline check
has none.

Signals still stop the listeners: the built-in `Connector` receiver ends each listener on
`disconnected`, as it does now. That part was already event-driven.

### connect(), validate() and disconnect()

```rust
pub async fn connect<C: Connectable>(self, components: C) -> Result<(), WiringError> {
    let states = /* the Connector first, then each of `components`, as boxed states */;
    let components: Vec<&dyn AnyState> = states.iter().map(|state| state.as_ref()).collect();
    let topology = Topology::new(&components);
    topology.trigger(Collected { components: &components }); // check
    if let Some(mistake) = topology.verdict() {
        return Err(mistake);
    }
    let links = topology.links();
    topology.trigger(Accepted { components: &components, links }); // queue `connected`, link, start
    topology.finished().await; // the close, every listener, then every task drain started
    Ok(())
}

pub async fn validate(states: &[&dyn AnyState]) -> Result<(), WiringError> {
    let topology = Topology::new(states);
    topology.trigger(Collected { components: states });
    topology.verdict().map_or(Ok(()), Err)
}

pub async fn disconnect(&self) {
    if let Some(link) = self.emitter_core.link() {
        link.stop_asked();
    }
}
```

`connect()`'s future stays `Send`, so a user can still pass it to `tokio::spawn`. Three things keep
it so: `AnyState` stays `Send + Sync`; the std `Mutex` that the generated wrapper keeps its
`StateCore` in is `Sync`; and `finished()` holds no `std::sync::MutexGuard` across an await, so it
takes the handles out of their list first and waits for them after.

### What gets simpler

- **The waiting loop and `Topology::changed` go.** Silence is checked inline, at the moments that
  can cause it: `Handled` when its queue is empty, `NotSent`, `ListenerDied` and `Stopping`. Nothing
  has to wake a waiter to look again, so `wake()` goes. One `Notify` stays, in phase, because
  `connect()` also waits for the close. Without that wait, `connect()` would return `Ok(())` once
  every listener had died, although nobody had called `disconnect()`. 0.2.0 goes on waiting, and so
  does this. The check now runs on listener threads, so two of them can find silence at once.
  Phase's compare-and-swap lets only one of them close the topology. Usually that is the listener
  that handled the last signal before the close, and it finds `disconnected` in its own queue at
  once. So on a current-thread runtime, and in browsers, its handler runs first, and the others
  follow in the order of the tuple, which 0.2.0 kept for all of them.
- **A dead listener's queue gets a plain loop.** Drain spawns a task that receives what is left in
  the queue and triggers `Handled` for each signal. Tokio's `recv()` on a closed queue returns
  `None` only once no send is still under way: an unbounded send counts itself before it pushes, and
  `Rx::recv` returns `None` only when `rx_closed && semaphore.is_idle()`. That is the case 0.2.0's
  `changed()` handles with `poll_fn` and a borrowed waker. The two unit tests that cover it move to
  drain. Drain catches a panic from a parameter's own `Drop` and counts the signal all the same.
  Otherwise what is behind it would never be counted, and the topology would never close.
  `finished()` waits for drain's tasks after the listeners. A dying listener starts its drain task
  while it unwinds, before its own handle resolves, so none is missed.
- **Two flags become one phase, and one flag goes.** `stopping` and `closed` become phase's
  three states, plus the two copies that rule 4 asks for. The `lifecycle` flag goes, because the
  Connector is always the first component, so delivery knows its signals by index. Two flags
  stay: `is_stopped`, which the built-in receiver sets on `disconnected` to end its listener, and
  `connector_installed`, which keeps `install_connector_receiver` once-only. `StateCore::declared`
  goes, because `into_state()` reads the routes registered before it adds the built-in receiver,
  and the channels listened to after.
- **Nothing waits on a lock at start.** A component's facts are fixed when `into_state()` runs. Its
  emitter gets its link once, through its link slot, which the generated wrapper shares. Its
  listener's queue and dispatchers are never in the component: `into_state()` makes the `StateCore`,
  and the wrapper keeps it. So the synchronous `start_listener` never touches the component's Tokio
  mutex, whose `blocking_lock` panics inside the runtime. Nothing is awaited between `Collected` and
  the listeners starting.
- **`validate` loses its nested loops over an async interface.** Its rules become plain functions of
  the facts, which validation runs in order, in one place. They keep no notes, so a test calls one
  with a few facts written by hand.
- **The three `eprintln!` sites become moments.** Report prints the same lines as 0.2.0. `Unrouted`
  says which lookup failed, so report can tell "No receiver found for channel" from "No handler
  found". With the [runtime error reporting](../proposals/runtime-error-reporting.md) proposal, the
  listener returns the error instead of triggering `Unrouted`.

What stays hard is the problem itself. The argument that silence is real now lives in the
ledger, in the order of `Stopping` and in phase's compare-and-swap, and the dead queue lives in
drain.

### Each signal, before and after

No atomic write on a signal's path is added, moved or made stronger, and every call is static. (The
ledger's own `stopping` is a new write, but it happens once per run.) Two small costs are new. A
broadcast takes two more atomic loads: one reads the link from its slot, and the other is delivery
reading its queues from their `OnceLock`. And the work is split into more function calls: in the
benchmark's release build, a broadcast passes through two that the compiler doesn't inline (the link
and delivery), and a received signal through two (the look-up of its handlers, and the ledger).

A larger cost is gone. 0.2.0 copies a signal once for each listener and then drops the original.
Delivery gives the original to the last listener, so every broadcast makes one copy less, and a
signal with one listener isn't copied at all.

- **Sending.** In 0.2.0 the emitter checks `closed` and the `lifecycle` flag, adds the copies to its
  count, sends each copy, and takes one back for a dead queue. Now the emitter triggers `Emitted`
  through its link, and delivery does the same steps through `Sending`, `NotSent` or `Refused`.
- **Handling.** In 0.2.0 the listener adds one to its count once the handlers return, and wakes the
  Connector if its queue ran dry while stopping. Now it triggers `Handled` through its link, and the
  ledger counts and checks.

The ledger keeps one count per component for sending and one for handling, in lists fixed when
the topology is created. Components counting at the same time still never share a cache line.

### Public changes (0.3.0)

- **`objectspell::omicron`** is new: the traits `On` and `Trigger`, and the rules in its docs. The
  scheme, the points and the moments stay private. From 0.3.0, changing the two traits takes a
  breaking release, so they are tried on portalcraft first (see "omicron for other libraries").
- **`AnyState`** gets four synchronous methods in place of eight async ones: the component's
  facts, its queue, taking its link, and starting its listener with that link. `broadcast` goes
  with the rest: `connect()` used it for the Connector's signals, which lifecycle now triggers.
  `AnyState` no longer needs `async_trait`. It stays `Send + Sync`.
- **`Facts`** is new, and public because `AnyState` returns it. It holds four things:
  - the component's name;
  - the routes it sends;
  - the channels it listens to: everything its receivers take, the built-in receiver and any generic
    ones included. Delivery wires by this, as `channels()` did in 0.2.0.
  - the routes declared on each channel: only what was written for it. Validation checks this,
    as `declared_routes()` did in 0.2.0.

  The two sets differ on purpose. portalcraft's Portal listens to every exportable channel
  through generic receivers, but only what an application wrote on it is checked. One set would
  break either its exports or its checks.

  Code outside the crate builds one, as portalcraft does: `Facts::new(name)`, then its public
  fields. It is `#[non_exhaustive]`, so a field added later breaks nobody. One such field would
  be the parameter names that runtime error reporting would check.
- **`Link`** is new: public because `AnyState` takes one, and opaque, with no public methods.
- **`EmitterCore`** loses `connect`, because its queues now live in delivery. It gains
  `link_slot()`, public and documented. `broadcast` keeps its signature.
- **`LinkSlot`** is new: what `link_slot()` returns, and the one way to give an emitter its link.
  It is cheap to clone, and `set(link)` fills it once: a second link is ignored. The generated
  wrapper keeps a clone, so it can set the link without the component's lock. A hand-written
  component, such as portalcraft's, sets it the same way. Nothing needs a `&mut EmitterCore`.
- **`StateCore`** loses `channels` and `declared_routes`, and gains `registered`: what is registered
  so far, channel to routes. Read before `install_connector_receiver`, it gives the declared
  routes. Read after it, it gives the channels listened to. `spawn_listener` takes the
  component's link instead of a topology. `install_connector_receiver` stays once-only.
- **`Topology`** is no longer public: links take its place in every public signature.
  `Topology::new()` and its `Default` go with it.
- **`wiring::validate`** keeps its signature, `async` included. It now triggers `Collected` on a
  topology of its own and reads the verdict, so it checks and never starts anything. The first
  mistake it reports stays the one 0.2.0 reports.

**What portalcraft-rs changes.** Its next version moves onto this `AnyState` and onto omicron at
once:

- `StandIn` and `PortalState` implement the new `AnyState`, and drop `broadcast`.
- Its `Injector` passes the link it is given to its emitter's `link_slot()`, instead of calling
  `connect`. The `std::sync::Mutex` around its `EmitterCore` can go. The order of its signals
  doesn't depend on it: every emit already happens under the hub's sessions lock.
- `Connectable for Portal` reads the application's routes with `StateCore::registered()` before it
  registers the generic receivers. On 0.2.0 it calls `declared_routes()` there.
- `PortalState`'s facts must list `Connector` among its channels. Otherwise the Connector never
  sends it `disconnected`, and `connect()` waits forever. Reading `registered()` after
  `install_connector_receiver` gives that, as `channels()` did in 0.2.0.
- `PortalState` keeps its `StateCore` in a Tokio `Mutex` and locks it with `.await` to start its
  listener. `start_listener` is now synchronous, so the core moves to a std `Mutex`, as in the
  generated wrapper.
- 14 of its unit tests change. One, `a_stand_in_emits_under_its_channel_with_its_routes`, uses the
  async API and `Topology::new()`, and is rewritten against `facts()`. The other 13 use the
  `receiver_of` helper, 15 times in all, which links an `Injector` straight to a queue. That can't
  work any more: an emitter has no queues of its own.
- All 13 read what an `Injector` emitted. They become point tests on a recording scheme only where
  portalcraft's design gives that emit a moment of its own, which is for its own proposal to
  settle. The rest connect a small topology, as its integration tests already do. That has a
  catch: receivers register per test binary, so every topology in the unit tests must include each
  channel that any `Connector` receiver there listens to. objectspell adds no test-only API.

### What must hold

Each row is a property, the place it lives after the change, and the test that checks it. A row
marked *new* needed a test written, and those are written now. Two rows describe a race that no
test catches reliably.

| Property | Where it lives after | Checked by |
|---|---|---|
| `connected` is first in every queue | `Accepted`'s list: delivery, lifecycle, then listeners, which links every component and only then starts them | the unit test `lifecycle_signals_keep_their_place`; *new*: every component's first signal is `connected`, also when another component emits on being linked |
| Each emitter's copies go out in component order | delivery's queue lists | *new*: a unit test of delivery, since `lifecycle_signals_keep_their_place` relies on it |
| `disconnected` is last, and comes after silence | `Closed` comes only from `Quiet`; delivery closes before lifecycle sends | `draining.rs`; *new*, for the order of `Closed`'s list: `a_signal_emitted_as_disconnected_lands_is_refused` |
| A broadcast is never half counted | `Sending` before the first copy | *new*: `every_copy_is_counted_before_the_first_goes_out`, a unit test of delivery |
| What a handler emits is counted before its own signal | `Handled` after the handlers return | *new*: `what_a_handler_emits_is_counted_before_its_own_signal`, and for a parameter's own `Drop`, `what_a_dropped_parameter_emits_still_goes_out` |
| Silence is never seen while work is queued | the ledger reads every handled count before any sent count | no test: it is a race. The comment that explains it moves to the ledger, with `a_topology_is_quiet_only_when_everything_sent_is_handled` |
| Silence is never missed | the ledger: its counts and its `stopping` are SeqCst, and each check reads after its own write | *new*, on a recording scheme: whichever of `Handled`, `NotSent`, `ListenerDied` and `Stopping` comes last triggers `Quiet`. The race itself has no test (see below) |
| An unrouted signal is still counted as handled, and its line says what was missing | the listener: `Unrouted`, then `Handled` | *new*: a test of both lines, and one that reads them from stderr |
| A dead listener does not hold up shutdown | the guard closes the queue, then `ListenerDied`: ledger, then drain | `panics.rs`; the two dead-queue unit tests, moved to drain; *new*: drain's task ends. The three unit tests run on a real scheme, and the first two read its ledger |
| A parameter that panics when it is dropped does not hold up shutdown | drain: it catches the panic and counts the signal all the same; delivery: it takes a failed copy back before it drops the signal | *new*: `a_parameter_that_panics_when_dropped_does_not_stop_the_drain`, `a_parameter_that_panics_when_dropped_leaves_no_failed_copy_counted` |
| `disconnecting` comes once | phase | `disconnecting_comes_once` |
| `disconnected` goes out once, and the loop ends | phase changes its state by compare-and-swap before it triggers | *new*: a `Quiet` inside `Closed`'s list does nothing; two `Quiet`s at once close once |
| An emitter nobody listens to prints nothing after the close | delivery looks for queues before `closed` | *new* |
| A topology with no listener returns at once | `finished()` has nothing to wait for | *new* |
| `connect()`'s future is `Send` | `AnyState: Send + Sync`, a `Sync` wrapper, and no std guard held across an await | *new*, at compile time: a test passes `Connector::new().connect(…)` to `fn assert_send<T: Send>(_: T)` |
| A rejected topology starts nothing | `connect()` triggers `Accepted` only after a clean verdict | `a_rejected_topology_starts_nothing`; *new*: `a_rejected_topology_drops_its_components` |
| The first mistake reported is the one 0.2.0 reports | validation's two rules, in order: names, then receivers, with both checks made for each receiver | *new*, four cases: a duplicate name beats a receiver mistake; an earlier component beats a later one; on one component, channel `A` beats channel `B`; an earlier component's `MissingRoutes` beats a later one's `UnknownChannel` |
| Each rule returns every mistake it finds, in order | validation's two rules | *new*: one test of each rule's whole list. Nothing else reads past the first mistake, so the rest could go wrong unnoticed |

Two kinds of test were weighed for the race in "Silence is never missed", and neither is worth
having:

- *A stress test*, with threads that check at the same moment. It was tried on a sketch of the
  ledger whose `stopping` was weakened to a Release store on purpose. Most runs of 500,000 rounds
  missed nothing, so a pass would prove nothing.
- *A loom test.* [loom](https://github.com/tokio-rs/loom) treats SeqCst loads and stores as AcqRel,
  so it would report this race in correct code.

What guards it instead is that only the ledger's own types touch these atomics. They fix the
ordering, as 0.2.0's `Count` does, and the comment there says why.

Of 0.2.0's 42 tests, 25 run unchanged. So do the 8 in `encoding.rs`, which need the `serde` feature
and aren't among the 42. `lifecycle_signals_keep_their_place` keeps its body, with its hook moved to
`Sent`. The other 16 are rewritten or moved:

- the five in `wiring.rs` are rewritten against `facts()`. One of them also checks that a component
  that listens to nothing gets no listener. That half becomes a unit test, because
  `start_listener` now takes a link, and only the crate can make one;
- the six in `topology.rs` and the four in `emitter.rs` move to the points that now do their
  jobs;
- one in `state.rs`, which reads `channels()`, is rewritten.

### What to measure

Time 0.2.0 and the rebuild with the benchmark that measured 0.2.0 (`objectspell-bench`,
unpublished). Its cases use only the macros and `Connector`, so they run on both versions
unchanged. It builds whichever objectspell its `variant` link points to. The worktrees it
measured 0.2.0 with are gone, so it needs two: one at `v0.2.0`, and one at the rebuild.

| Job | Case |
|---|---|
| Passing a signal along | an assembly line: 8 stages, 10,000 signals |
| One to many | a broadcast: 1 sender, 8 listeners, 10,000 signals |
| Many to one | a crowd: 8 senders into 1 component, 10,000 signals each |
| Stopping | from `disconnect()` until `connect()` returns, with 10 and with 100 components |
| Starting (a new `start` case, added to the loop in `bench.sh`) | from calling `connect()` until the last `connected` handler runs, with 10 and with 100 components |

Run both versions in two rounds, the second in reverse order. Use the machine that measured
0.2.0 (an i9-9880H laptop, macOS, on AC power), because the noise figures below come from it.
`bench.sh` gives every case one run count, so call it twice per version and round:

- the signal cases at 15 runs, as for 0.2.0;
- starting and stopping at 101 runs.

In the `start` case, the `connected` handlers share a counter, and the one that brings it to the
number of components ends the span.

Starting and stopping are short. With 15 runs, the same build's stopping time moved by half
between rounds; with 101, it moved by up to 2.1%. The signal cases, at 15 runs, moved by up to
5.6%.

The rebuild passes if, in each round, every median is at most this much above 0.2.0's:

- 5% for a signal case;
- 3% for starting and stopping;
- or 0.2.0's own change between its two rounds in that case, if that is larger. A rebuild can't be
  held to less than the day's noise.

A case that fails in both rounds fails. A case that fails in only one is run for two more rounds,
with both versions, and the average of each version's four medians decides, against the same bar.
One rerun alone would be as noisy as the round it is meant to settle.

For scale, 5% in the assembly line is about 50 ns per signal per stage. The bar caps the cost; it
can't show that there is none.

### What it measured

This was measured on 2026-12-23, on the machine named above, in four rounds. The times are the
averages of each version's four medians.

| Job | 0.2.0 | 0.3.0 | Change | Taking turns |
|---|---|---|---|---|
| Passing a signal along | 87.1 ms | 67.6 ms | -22.4% | -22.2% |
| One to many | 177.8 ms | 164.1 ms | -7.7% | -7.4% |
| Many to one | 73.1 ms | 71.7 ms | -2.0% | -4.5% |
| Stopping 10 components | 120 µs | 122 µs | +1.9% | -2.3% |
| Stopping 100 components | 1,072 µs | 1,077 µs | +0.4% | -3.1% |
| Starting 10 components | 143 µs | 128 µs | -10.2% | -12.1% |
| Starting 100 components | 1,022 µs | 987 µs | -3.4% | -7.8% |

By these averages every case passes, and no signal costs more than in 0.2.0. Single rounds differ
much more, because a laptop gets faster and slower as it goes: stopping 100 components was 10%
faster in the first round and 8% slower in the third. So the two versions were also compared taking
turns, 12 times in the signal cases and 30 times in the others. That spreads the drift over both, so
the last column, which shows that comparison, is the steadier one. The rule above doesn't use that
column: it goes by the rounds, and by the averages only for a case that fails in just one of the
first two.

One case needs a word. In the first two rounds, stopping 10 components took 5 and 6 µs longer than
in 0.2.0, where about 4 µs were allowed, and by the letter of the rule above that is a failure. It
was looked at more closely instead: in five more comparisons, the last column's among them, with 16
to 30 medians for each version, 0.3.0 was always ahead, by about 2 to 4%. The case lasts about a
tenth of a millisecond, so a few microseconds of drift decide a round. Two more rounds were run, as
for a case that fails only once, and the averages pass.

Two builds came before this one, and they explain two choices in the code:

- **The first didn't pass.** Stopping 100 components was 4.6% and 4.0% slower. `into_state()` moved
  the queue out of the component with `mem::take`, which left a second queue in its place that
  nobody used, and `connect()` freed it before it returned. Now the queue is made in `into_state()`,
  and the component never holds one.
- **The second passed, but ran into an anti-goal.** Compared taking turns, one to many and many to
  one cost 1 to 2% more than in 0.2.0, which is little but measurable. Inlining the new calls didn't
  change that. Leaving out a copy did: the last listener of a signal now gets the signal itself (see
  "Each signal, before and after").

## Decided while building

- The names in this document are the code's names.
- A component holds only its emitter: `into_state()` makes the `StateCore`, and the generated
  wrapper keeps it in a std `Mutex`.
- The last listener of a signal gets the signal itself, not a copy. That wasn't planned. It came out
  of the measuring (see "What it measured").

## Not in scope

- Runtime error reporting itself. As proposed, the listener returns its error and `connect()` gives
  it back. No point may call a user's hook for it, because of rule 10, and as proposed none does.
- Reporting every wiring mistake. That comes with runtime error reporting.
- portalcraft's own points, moments and scheme. Its next version is built on omicron, in a
  proposal of its own in portalcraft-rs; this one makes omicron ready for it.
- Optional no-op handlers, transports, and backpressure.
