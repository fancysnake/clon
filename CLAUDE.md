# clon

Duplicate code detector. Method: Bulychev, Minea, "Duplicate code detection using
anti-unification" (SYRCoSE 2008), available from <http://clonedigger.sourceforge.net>.
A local copy is `syrcose08.pdf`; it is not committed. Implemented from the paper
only; do not read or port the original Clone Digger source (GPL). This project is MIT.

## Commands

mise owns the toolchain. Never run a bare `cargo`.

- `mise run test` — tests; `mise run test -- <name>` for one test
- `mise run lint` — rustfmt check and clippy
- `mise run fullcheck` — the gate before a commit
- `mise run mutants` — mutation tests; `mise run coverage` — line coverage

## Layout

`src/lang.rs` turns source into trees and is the only module that knows tree-sitter.
A new language is one `LangSpec` entry there plus its grammar crate behind a cargo
feature. `tree`, `antiunify`, `cluster` and `detect` never see a language.
