# work-system

Work system kernel: single binary, kernel-first (Rust).

An append-only journal with deterministic fold, hash-chained records, capability signing, and an MCP (stdio) server exposing the board and workflow tools. Formal specifications live in `formal/` (Quint) and `verus/` (Verus proofs); continuous verification runs in `.github/workflows/verify.yml`.

## Build and test

```sh
cargo build --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

The toolchain is pinned in `rust-toolchain.toml`. Some VCS tests expect `jj` on `PATH`.

## License

MIT — see `LICENSE`.
