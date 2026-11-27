# Examples

Each is a crate in the workspace, so run them from anywhere in the repository:

```bash
cargo run -p simple
cargo run -p pubsub
cargo run -p pipeline
```

**`simple/`** — the smallest complete topology. `X` sends one message, `Y` shows it, and the
program stops once `Y` reports it is done. Start here.

**`pubsub/`** — several components at once. `Weather` and `News` publish updates on their own
schedules, `Monitor` logs everything, and `App` shuts the program down once both sources have
finished.

**`pipeline/`** — shutdown at work. `Producer` emits five items and `done`, `Refiner` takes 100 ms
for each, and `Store` writes them to a file. `Connector` calls `disconnect()` on `done`, long
before most results exist, and the file still ends up complete: the topology drains first, and
`Store` writes its footer on `disconnected`. If `Store` cannot create the file, it emits
`file_creation_failed`, and `Connector` calls `disconnect()` on that too. `disconnect()` acts once,
so whichever comes first starts the shutdown.

All three use the usual layout: one module per component, holding the component, its emitter
block, and the receivers that listen to it. No component refers to another's types — only
`main.rs` knows the full list.

All three exit on their own. None calls `std::process::exit`: each ends by calling `disconnect()`, which announces the
shutdown with `disconnecting`. Once the topology is silent, `connect()` emits `disconnected`, the
last signal, waits for every `disconnected` handler to return, and returns itself.
