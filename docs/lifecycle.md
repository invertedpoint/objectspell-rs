# Lifecycle

## Starting

```rust
Connector::new().connect((X::default(), Y::default())).await?;
```

`connect` does five things, in order:

1. **Checks the wiring.** Every receiver must name a connected component and handle all of its
   signals, and no two components may share a name. A problem returns here, before anything is
   linked or started. See [Wiring](wiring.md).
2. **Finds the listeners of each component,** by name.
3. **Queues `connected`** for every listening component. No component can emit yet and no listener
   has started, so it is the first signal in every queue.
4. **Links each component to the topology.** From here on, what it emits reaches its listeners.
5. **Starts a listener** for every component that listens to something. A component with no
   receivers gets none — it has nothing to do and nothing to stop.

`connect()` does not return until the topology shuts down. It is normally the whole program.
Dropping its future stops nothing: the listeners keep running, and `disconnected` still goes out
once the topology has been disconnected and is silent. Only a component that listens to nothing is
dropped with the future, because it has no listener to keep it.

## The `connected` signal

`connected` is the entry point. Listen for it on whichever component should act first:

```rust
// in x.rs
#[objectspell::receiver]
impl Connector for X {
    async fn connected(&self) {
        self.action().await;
    }

    async fn disconnecting(&self) {}

    async fn disconnected(&self) {}
}
```

All three methods are required, because the Connector declares three signals — `disconnecting`
and `disconnected` may do nothing.

Every component that listens to anything is given a built-in `Connector` receiver, so it ends at
`disconnected` whether or not you wrote a handler for it. Writing your own does not displace the
built-in: both run, yours first.

## Stopping

Any component can end the program by calling `disconnect()` on the Connector:

```rust
// in connector.rs
#[objectspell::receiver]
impl Y for Connector {
    async fn completed(&self) {
        self.disconnect().await;
    }
}
```

Shutdown has two signals, and a wait between them:

1. **`disconnecting`.** `disconnect()` emits it, once: a second call, from anywhere, does
   nothing. It stops nothing. Every component is still connected, keeps handling what is queued
   and what arrives, and hears what the others emit.
2. **Silence.** The topology goes on until it is silent: no signal is queued anywhere and no handler
   is running.
3. **`disconnected`.** It goes out as soon as the topology is silent, and it is the last signal.
   Nothing else is handled anywhere after it. Every listening component handles it and ends, and
   `connect()` returns `Ok(())` once every `disconnected` handler has returned.

A topology is either active, with a signal queued or a handler running, or silent, waiting for
something outside it. Work in progress is never cut off: it is finished first.

There is no timeout and no forced stop. If nothing ever calls `disconnect()`, the program runs
forever, which is the normal case for a long-running service. A topology that never falls silent
after `disconnect()` never ends either.

`examples/pipeline` shows it at work: `disconnect()` comes before most of the results exist, and
the file is still complete when `connect()` returns.

### Rules for components

In one line: while disconnecting you are still connected, so the others hear you. Once
disconnected, nobody does.

- **On `disconnecting`, stop whatever brings in work from outside:** servers, timers, peers,
  spawned tasks. Wait for it there if you need to, because the topology is not silent while a
  handler runs. Do not wait there for work that needs the component's own handlers, which would
  wait on each other.
- **Signals keep arriving after `disconnecting`.** Handle them and emit as usual.
- **On `disconnected`, finish what carries work out of the topology:** flush, write trailers, let
  sessions send what is queued. `connect()` waits for these handlers, so this is the place for
  cleanup that needs `.await`. A release that needs none can stay in `Drop`. Components hear
  `disconnected` in no fixed order: if one cleanup has to come before another, do the second after
  `connect()` has returned. If the first does not have to wait for work in progress, it can move to
  `disconnecting` instead: `disconnected` goes out only once every `disconnecting` handler has
  returned.
- **What a `disconnected` handler emits is not delivered.** Nobody is listening any more, so each
  such emit prints one line on stderr, for example `Y.completed was emitted after disconnected
  and was not delivered`. A timer or task that was not stopped on `disconnecting` is out of
  contract: its emit after that can be refused with such a line or, if it overlaps
  `disconnected`, reach some receivers and not others, with no line.
- **Spawned tasks are not counted.** Silence is about queues and handlers, and a task a handler
  spawned is neither. `connect()` does not wait for it, and what it emits after `disconnected` is
  not delivered. Stop it on `disconnecting`.

## Message order

Each component has its own queue and handles one signal at a time, in arrival order. Handlers on
the same component never overlap, so its fields need no lock — and a handler may take
`&mut self`.

Across components there is no global order. If `X` signals `Y` and `Z`, both receive it, but
which finishes first is undefined.

Because ordering is per queue, work already queued is handled before a signal queued after it.
`connected` is queued before any component can emit and before any listener starts, so it comes
first everywhere. `disconnected` comes last: it is emitted only once the topology is silent, and
from then on emits are refused, so nothing is queued behind it, and it is handled after everything
that came before. The stop flag is read *between* signals, never during one, so a handler that is
already running always finishes.

What a handler emits while the topology winds down is handled like any other signal, up to
`disconnected`. Nothing a handler emits before then is dropped, except what goes to a component
that has died.

## Errors

Two kinds, and they behave very differently.

**Wiring errors** are returned from `connect()` as a `WiringError`, before anything starts. They
are recoverable in the sense that nothing has happened yet.

**A panic inside a handler** ends that component's listener. The panic is reported on stderr, but
`connect()` does not currently surface it. The remaining components keep running, and a dead
component does not keep them from shutting down: what was queued for it counts as handled, so the
topology can still fall silent. The one exception is the component that would have called
`disconnect()`. If that is the one that died, nothing ends the topology.

So handle expected failures inside your handlers. There is no retry and no dead-letter queue, and
a panicking handler is closer to a silent partial outage than to a crash.
