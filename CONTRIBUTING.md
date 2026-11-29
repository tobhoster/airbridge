# Contributing

```sh
cargo test                       # hermetic suite, a few seconds
AIRBRIDGE_ALLOW_NETWORK=1 cargo test --test hardware -- --ignored hardware   # real LAN and scanner
cargo bench --bench perf         # criterion baselines
scripts/perf-smoke.sh            # startup, idle RSS, idle CPU of the release binary
docker build --build-arg BRSCAN4=runtime -t airbridge:runtime . && scripts/test-image.sh airbridge:runtime   # published-image entrypoint edge cases
cd fuzz && cargo +nightly fuzz run scan_settings corpus/scan_settings seeds/scan_settings
```

- **Tests never touch the network.** `.cargo/config.toml` runs every test binary through `scripts/netns-runner.sh`, inside an empty network namespace. Set `AIRBRIDGE_ALLOW_NETWORK=1` for `cargo run` and the hardware suite.
- **Building needs `nasm`** for libjpeg-turbo's SIMD code.
- **CI** fails if the suite takes over 15 s, if a benchmark regresses more than 20% against the base commit, or if the image exceeds `container-size-budget`. It also fuzzes ScanSettings for 60 s.
- **Published image.** `.github/workflows/image.yml` builds the `BRSCAN4=runtime` image natively on amd64 and arm64, runs `scripts/test-image.sh` on each, then pushes both and merges them into one multi-arch tag on `ghcr.io`: `main` gets `:latest`, `:sha-…`; a `v*` tag gets `:1.2.3`, `:1.2`, plus `:latest`, `:sha-…` when it is `main`'s head. A `main` push whose commit carries a `v*` tag skips the build, so a release is built once. Pull requests only build and test.

Baselines measured on an Intel Core i7-12700T:

| Metric | airbridge | AirSane |
|---|---|---|
| JPEG, 600 dpi US Letter RGB | 116 ms | 128–131 ms (`scripts/airsane-jpeg-baseline.sh`) |
| ScannerCapabilities p99 | 0.12–0.28 ms | — |
| Startup to first announcement | ~25 ms | — |
| Idle RSS / CPU | 6.3 MiB / ~0 | — |
