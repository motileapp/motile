# Vendored crates

The server's terminal emulator, kept here so that an update in place can carry a terminal's screen
and parser into the new program. Both are their crates.io releases, under their own licences beside
them, used through `[patch.crates-io]` in the root `Cargo.toml`. Their tests, benches and examples are
left out, but for the few recordings in `alacritty_terminal/tests/ref` the server's tests replay.

- `alacritty_terminal` 0.26.0: serde on the grid's cursors, `Charsets`, `TabStops` and `TermMode`, and
  `Term::snapshot` / `Term::from_snapshot` with `TermSnapshot`: everything a terminal holds but its
  listener, selection, Vi mode cursor, damage and configuration.
- `vte` 0.15.0: serde on `Parser`, `Params`, `CursorStyle`, `CursorShape`, `CharsetIndex`,
  `StandardCharset` and `KeyboardModes`, and `Processor::snapshot` / `Processor::from_snapshot` with
  `ProcessorSnapshot`, which keeps a synchronized update's bytes and gives it a full timeout again.

A release that takes a newer version of either reads the snapshots of the one before:
`apps/server/src/terminal/snapshot.rs` has a version for them, and a test that reads the last one.
