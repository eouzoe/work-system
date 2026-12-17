# work-system

A single-binary, kernel-first work system. Each project's work is an append-only, hash-chained journal folded deterministically into a board of orders, stages, evidence, and intent. Agents interact through an MCP stdio server; the same engine binary also carries diagnostics and maintenance subcommands.

Version: `0.1.0` (Rust edition 2024, toolchain pinned in `rust-toolchain.toml`).

## Architecture

| Path | Responsibility |
| --- | --- |
| `src/journal.rs`, `src/mmaplog.rs`, `src/snapshot.rs` | Segmented append-only journal with hash chaining, recovery, segment rollover, single-writer lock, and manifest snapshots |
| `src/engine.rs`, `src/engine/` | Deterministic fold, actor loop, command validation, order/stage lifecycle, signed evidence and quality gates, prove execution, authorization and capabilities |
| `src/model.rs`, `src/transitions.rs` | Board/task state model and the generated command transition table |
| `src/orderdef.rs`, `src/intent.rs` | Declarative order definitions (conditions, deliverables, matrix, waivers, research refs, contract-first checks) and the intent classification fold |
| `src/mcp.rs`, `src/main.rs` | MCP stdio server (29 tools) and CLI diagnostics/maintenance entry points |
| `src/projects.rs`, `src/ship.rs`, `src/router.rs` | Project registry, materialized commits, anomaly routing |
| `formal/`, `verus/`, `.github/scripts/` | Quint specifications, Verus proof models, and checked-in generators for derived artifacts |
| `adapters/pi/` | Optional pi host adapter: registers the MCP server per project and exposes `work_said`; the kernel and workflow logic stay in Rust |

## Verification

Correctness evidence lives in the repository and in CI (`.github/workflows/verify.yml`):

- **Formal specifications**: Quint specs under `formal/` cover dispatch, event-chain protocol, step lifecycle, mmap storage, intent and intent gate, capability slots, condition strength, ship diff, and the incremental verification cache/batch-verdict model. CI typechecks every spec, runs witness tests, and runs TLC verification jobs for each spec.
- **Generated truth table**: `formal/dispatch.qnt` is the single source of truth for legal command transitions. `formal/transitions.json`, `src/transitions.rs`, and `verus/fold_proof.rs` are produced by `.github/scripts/gen_transitions_from_quint.mjs`, `.github/scripts/gen_transitions.mjs`, and `.github/scripts/gen_fold_proof.py`; CI regenerates them and rejects any diff.
- **ITF trace replay**: `tests/fixtures/itf/` contains TLA/Quint counterexample traces produced from `formal/eventchain.qnt` and `formal/stepflow.qnt` by `.github/scripts/gen_itf_traces.mjs` (quint 0.35.0). `tests/itf_replay.rs` replays them against the Rust kernel.
- **Rust test suite**: `cargo test --locked` covers unit, integration, and doc tests, including deterministic simulation seeds (`tests/dst_seeded.rs`), fault-injection journal backends (`tests/dst_fault_backend.rs`), journal fixture replay, MCP behavior, product behavior, order definitions, intent, auth, credential reopen, and repository hygiene.
- **Proof and analysis gates**: CI runs Verus proof models under `verus/`, Kani harnesses, Miri, a cargo-mutants missed-survivor ratchet (`baselines/mutants-baseline.txt`), a clean copy build, and a supply-chain audit.

## Build and test

```sh
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The Rust toolchain is pinned in `rust-toolchain.toml`. `jj` is expected on `PATH` for `work_init` and the related VCS tests. Node.js and Python 3 are only needed to run the artifact generators in `.github/scripts/`.

Optional host adapter tests:

```sh
bun test adapters/pi
```

Host-contract tests skip when the `@earendil-works/pi-coding-agent` package is not available.

## MCP server and host adapters

Running `work-system-rust` with no subcommand starts the MCP stdio server. The board location comes from `WS_ENGINE_DIR` (resolved relative to the project root when configured per project). Tools cover intent classification, order planning, stage lifecycle, proof and acceptance, disposition and priority, membership, micro tasks, and board inspection.

Configure clients per project root. A global local-MCP entry with a relative `cwd` can spawn one server per opened directory and create stray `.work-system-rust` directories; keep project configs scoped to the project that owns the board.

The optional pi adapter in `adapters/pi/` registers the MCP server only when a `work-system-rust` executable is available, and adds `work_said` so pi sessions can reference their user messages by the same 8-hex said id used by direct database queries. See `adapters/pi/README.md` for installation, `.pi/settings.json`, and the project `.pi/extensions/work-system` link.

## Trust and integrity boundaries

- The journal is single-writer per board. The server takes an OS file lock on the journal segment; a second server opening the same board falls back to a read-only snapshot and refuses mutations.
- Secrets and signing material live under the board directory with `0600` permissions. The same OS user is the trust boundary; a compromised process running as the same user is outside what the file-permission model can defend.
- Every mutation is a command recorded in the journal (or explicitly refused), and declared order conditions are executed by the engine when proving a stage. Gates live in engine code, tests, and formal specifications rather than in prose instructions.

## License

MIT — see `LICENSE`.
