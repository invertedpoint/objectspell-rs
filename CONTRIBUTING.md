# Contributing

Thanks for taking a look.

## Setup

```bash
git clone https://github.com/invertedpoint/objectspell-rs
cd objectspell-rs
cargo build --workspace
```

Rust 1.82 or newer. Nothing else to install.

## Checks

Run these before opening a pull request:

```bash
cargo fmt --all --check                                  # formatting
cargo clippy --workspace --all-targets -- -D warnings    # lints, warnings are errors
cargo test --workspace                                   # tests, including doctests
cargo doc --no-deps --workspace                          # rustdoc, no warnings
```

Both library crates carry `#![warn(missing_docs)]`, so an undocumented public item fails the
clippy step. `cargo test --workspace` also compiles and runs the README's quick start, so a
change to the API that the README demonstrates will fail there rather than rotting quietly.

And check the examples still run and still exit on their own:

```bash
cargo run -p simple
cargo run -p pubsub
cargo run -p pipeline
```

## Where things live

The internals are *points* that react to *moments*. Each point has one job and a file of its own in
`objectspell/src/points/`. `objectspell/src/scheme.rs` lists who reacts to each moment, and in what order.
The reasons are in the [design document](docs/design/2026-12-20-event-driven-internals.md).

## Writing tests

Receivers register themselves through [`inventory`](https://docs.rs/inventory), which collects
per **test binary** — that is, per file in `objectspell/tests/`. Components in one file are
invisible to another, but every topology *within* a file shares the same registrations.

The rule that follows: **every channel the `Connector` receives must be present in every topology
in that file.** If one test adds `impl Producer for Connector`, then every other `connect()` call
in that file must include a `Producer`, or validation rejects it with `UnknownChannel`.

When a new test needs a `Connector` receiver that the existing ones do not, add a **new file**.
Do not reshape the existing topologies to accommodate it. That is why the suite is split the way
it is:

| File | What it covers | `Connector` receivers |
|---|---|---|
| `wiring.rs` | registration and declared routes | none — never calls `connect()` |
| `by_hand.rs` | components written without the `state` macro, and their links | one, `Knocker` |
| `shutdown.rs` | stopping a topology | one |
| `ordering.rs` | work queued before shutdown | one |
| `draining.rs` | work in progress and `disconnecting` emits are finished | one |
| `panics.rs` | a panicking handler does not keep the topology from ending | one |
| `running.rs` | when components start, how long they live, a dropped `connect()` | one |
| `unwinding.rs` | a handler that panics while closing, a failing test while a topology runs | one |
| `waiting.rs` | what `connect()` waits for | none |
| `reports.rs` | the lines written to stderr, checked by running the test again | one |
| `validation.rs` | the three wiring errors | none, though it does call `connect()` |
| `macros.rs` | what the macros generate | none |
| `one_module.rs` | a component and all its receivers in one module | one |
| `lints.rs` | the macros emit nothing undocumented | none |
| `listener.rs` | a started listener can be waited on, however it ends | none |
| `encoding.rs` | the encoders of the `serde` feature, which it needs | none |
| unit tests in `src/connector.rs` | `disconnect()` during a broadcast | one, `Relay` |

The unit tests in `objectspell/src/` are a binary of their own, with one `Connector` receiver
(`Relay`, in `connector.rs`), so any other topology connected there must contain a `Relay`.

One more rule for them. Only `lifecycle_signals_keep_their_place` may send `Connector.connected`,
or any `Source` or `Relay` signal, through a real `Scheme`: its pause hook is global to the binary
and blocks on those. So a test of a point's reaction to `Accepted` calls the point with a
`Recorder`, and never triggers `Accepted` on a real scheme.

Three more things worth knowing:

- Components must be declared at **module scope**, not inside a test function. The `receiver`
  macro expands to an `inventory` submission, which needs item position.
- Prefer testing `wiring::validate` directly over building a topology. It is a plain async
  function over `&[&dyn AnyState]`, so a test of a *broken* topology needs no shutdown path and
  no `Connector` receiver at all.
- Wrap any topology that calls `connect()` in `tokio::time::timeout`. A shutdown bug otherwise
  hangs the suite instead of failing it.

## Releasing

CI runs the checks above on stable, runs the tests again on the declared MSRV, and does a
`cargo publish --workspace --dry-run` on every push to `main`.

A release is a tag:

```bash
git tag v0.1.1 && git push origin v0.1.1
```

`.github/workflows/release.yml` refuses a tag that disagrees with the workspace version, re-runs
every check, and publishes. It re-runs them rather than trusting that the tagged commit was green
because **a published version can never be replaced, only yanked**.

`cargo publish --workspace` handles the ordering: `objectspell` pins `objectspell-macros` at an
exact version, so the macro crate has to land first.

Before tagging, move `CHANGELOG.md`'s `## Unreleased` section to the new version number.

The workflow checks crates.io first and skips the upload if that version is already there, so
re-running a release is safe and the `v0.1.0` tag does not fail on the version that was published
by hand. If it finds *some* but not all of the crates at that version — a half-finished release —
it stops rather than guessing, and the rest has to go up manually.

**If `cargo publish --workspace --dry-run` fails locally** with errors inside macro-generated
code — missing trait methods, calls to functions that no longer exist — suspect a stale compiled
proc-macro before suspecting the crate. `cargo clean` and try again. CI starts from an empty
target directory and does not hit this.

## Notes

- Keep the dependency count at four. `Display` and `Error` are written by hand rather than
  pulling in a derive crate, and that is a deliberate trade.
- Public behaviour changes should come with a documentation update in `docs/`, and a line in
  `CHANGELOG.md`.
- Ideas that need to land in more than one place live in `docs/proposals/`.
