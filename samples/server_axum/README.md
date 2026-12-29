# Axum server sample

A standalone Rust HTTP server (outside the workspace dependencies) that runs a compiled Drip
parser using `drip-embed`.

## Build the Drip module

```sh
drip build samples/server_axum/parsers/ledger.drip samples/server_axum/out/ledger --export parse_csv
```

## Run the HTTP integration test

```sh
cargo test --manifest-path samples/server_axum/Cargo.toml
```

## Run the server

```sh
cargo run --manifest-path samples/server_axum/Cargo.toml -- samples/server_axum/out/ledger
```

Then post CSV text to `POST /parse`:

```sh
curl -X POST http://127.0.0.1:3000/parse \
  --data-binary $'rent, -1200, 2026-12-01\nsalary, 3500, 2026-12-15'
```
