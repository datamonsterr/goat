# Final Tail Splits and Production Unwrap Hardening

## Goal
Decompose the final 3 remaining non-`physical_ios` >1,000L / cliff Rust files (`crates/goat2-host-device/src/device/test_support.rs`, `crates/goat2-engine-acp/src/engine/protocol_v2_tests/permissions_and_events.rs`, and `crates/goat2-host-forge/src/forge/native/http.rs`) into cohesive submodules well below the size ceilings while preserving every public export and test, and eliminate all genuine production `.unwrap()` / `.expect()` panic sites across `crates/goat2-host-forge/src/` and `crates/goat2-host-device/src/device/` (excluding `physical_ios/` and `device/toolchain*`).

## Baseline & Audit Evidence
- Baseline commit: `d3a821103c1` (`origin/goat2`), audited 2026-12-29.
- Observed file sizes at baseline:
  - `crates/goat2-host-device/src/device/test_support.rs`: 1,007 lines (> 1,000L ratchet)
  - `crates/goat2-engine-acp/src/engine/protocol_v2_tests/permissions_and_events.rs`: 1,142 lines (21 tests; > 1,000L ratchet)
  - `crates/goat2-host-forge/src/forge/native/http.rs`: 1,000 lines (at cliff)
- Observed ratchet baselines (`pnpm check:ratchets` on `d3a821103c1`):
  - `rust-file-lines-over-1000`: 111 / 118
  - `rust-production-unwrap-expect`: 1,222 / 1,610
  - In-scope `rust-production-unwrap-expect` inventory (via `scripts/lib/ratchet-source.ts`): 42 total (21 genuine production sites in `crates/goat2-host-forge/src/`, 16 genuine production sites in `crates/goat2-host-device/src/device/`, plus 5 `#[cfg(any(test, feature = "test-support"))]` test-helper assertions in `device/test_support.rs`).
- Allowlist audit (verified untouched):
  - `scripts/secret-access.tsv`: `forge/credentials.rs` (1) and `forge/github_app.rs` (1) unchanged.
  - `scripts/lib/os-side-effect-allowlist.ts`: `device/operations.rs` (3 `xcrun simctl` calls) unchanged.
  - `crates/goat2-host/tests/vault_fence_starts.rs`: `device/local_host.rs` (2 spawns) unchanged.
  - `scripts/lib/spawn-guard-allowlist.ts`: `forge/fenced_starts.rs` unchanged.

## Decisions
1. **Structural decomposition with zero public API or test loss:**
   - `device/test_support.rs` (1,007L) -> `test_support.rs` (291L, `FakeDeviceHost` + `FakeServer` + test setup helpers), `test_support/hub_state.rs` (310L, `FakeHubDevice`/`FakeHubLog`/`FakeHubState` + PNG fixtures), `test_support/hub_routes.rs` (420L, Axum routes and WS/MJPEG/AVCC handlers). All existing `pub` exports preserved at `device::test_support::*`.
   - `protocol_v2_tests/permissions_and_events.rs` (1,142L) -> `permissions_and_events.rs` (48L, shared helpers), `permissions_and_events/permissions_and_steering.rs` (480L, 9 tests), `permissions_and_events/finalize_and_media.rs` (451L, 9 tests), `permissions_and_events/auto_shell.rs` (170L, 3 tests). All 21 tests preserved verbatim.
   - `forge/native/http.rs` (1,000L) -> `http.rs` (48L, module docs & re-exports), `http/client.rs` (446L, `ForgeHttpClient` + `send` loop + body reader), `http/types.rs` (373L, config/method/error/auth/request builders), `http/response.rs` (161L, `ForgeResponse` + status mapping + `Retry-After` parsing).
2. **Production `.unwrap()` / `.expect()` hardening (37 genuine production sites -> 0):**
   - `forge/mod.rs` (5): poisoned mutex recovery via `lock_state` (`PoisonError::into_inner`, matching `forge/read_flight.rs`); wrap-safe collision-checked `next_surface_id` avoiding `.expect()`.
   - `forge/credentials.rs` (2): RFC 2104 zero-padded 64-byte key for infallible `Hmac::<Sha256>::new` (verified bit-for-bit identical via unit test); infallible length-prefixed SHA-256 framing in `watch_scope_key`.
   - `forge/git_actions/status.rs` (2): propagate semaphore close via `GitActionError::Unavailable` in `WorktreeSlot::read` and `let Ok(_global) = ... else { return; }` in background index refresh.
   - `forge/pr_watch/changes.rs` (2): `map_or_else` fallback in `context_bytes`; `OnceLock<Option<Regex>>` for `CODERABBIT_ACK_PATTERN` with compilation unit test.
   - `forge/pr_watch/cursor.rs` (1): propagate serialization failure as `None` via `collect::<Option<Vec<_>>>()?`.
   - `forge/merge_proof.rs` (9): `filter_map`/optional `LazyLock<Option<Regex>>` with unit test asserting all 14 static rules compile.
   - `device/hub_routes.rs` (4) + `device/hub_proxy.rs`: replaced all 4 runtime regex lists with exact structural path matchers (`is_allowed_path`, `is_mutable_path`, `is_allowed_ws_path`, `webrtc_signal_kind`), eliminating regex compilation while preserving fail-closed route/method boundaries.
   - `device/local_host.rs` (2): replaced per-call `Regex::new(r"\bemulated\b")` / `r"\bimagefile\b"` with exact word-boundary `contains_word` helper.
   - `device/media_tickets.rs` (1): RFC 2104 zero-padded 64-byte key for infallible `HmacSha256::new`, verified bit-for-bit identical via unit test.
   - `device/operations.rs` (5) & `device/actions_android.rs` (3): `OnceLock<Option<Regex>>` / `LazyLock<Option<Regex>>` with unit tests asserting every pattern compiles and matches.
   - `device/proxy.rs` (1): `unwrap_or_else` with `tracing::warn!` fallback to `reqwest::Client::new()`, matching existing workspace pattern.
   - The 5 remaining sites in `device/test_support.rs` (4) and `device/test_support/hub_state.rs` (1) are `#[cfg(any(test, feature = "test-support"))]` test-helper assertions and were intentionally left untouched rather than masked with fake `panic!()` wrappers.

## Active Branches/SHAs
| Branch | Owner (lane/thread) | Scope | Tip or landed SHA (date) |
|---|---|---|---|
| `feat/final-tail-splits-and-unwrap-hardening` | Scoped `$cxc-loop` lane | Final 3 tail splits + production unwrap hardening in `goat2-host-forge` and `goat2-host-device` | Pre-review commit pending (2026-12-29) |

## Verification Proofs
- `rustfmt --edition 2024 --check` on all 24 modified/created `.rs` files -> exit 0 (observed now).
- `cargo clippy --locked --all-targets -p goat2-host-device -p goat2-host-forge -p goat2-engine-acp -- -D warnings` -> exit 0, 0 warnings (observed now).
- `cargo test --locked -p goat2-host-device --features test-support --no-run` -> exit 0 (observed now).
- `RUST_TEST_THREADS=4 cargo test --locked -j 2 -p goat2-engine-acp --lib protocol_v2_tests` -> 75 passed, 0 failed; `permissions_and_events` test count = 21 (observed now).
- `RUST_TEST_THREADS=4 cargo test --locked -p goat2-host-forge` -> 883 passed, 4 failed (all 4 failures are pre-existing Windows-only `Path::new("/repo").is_absolute()` rejections in untouched `crates/goat2-host-forge/src/forge/pr_batch_reads_tests.rs`).
- `RUST_TEST_THREADS=4 cargo test --locked -j 2 -p goat2-host-device --lib -- --skip android_env::tests` -> 457 passed, 0 failed, 1 ignored, 14 filtered out (full `goat2-host-device` run had 467 passed, 4 failed — all 4 are pre-existing Windows path-separator assertions in untouched `crates/goat2-host-device/src/device/android_env_tests.rs`).
- `pnpm check:ratchets` -> exit 0; `rust-file-lines-over-1000`: 111 -> 109 (-2); `rust-production-unwrap-expect`: 1,222 -> 1,185 (-37) (observed now).
- `py scripts/check-layers.py --manifests` -> `ok, 80 crates, 0 without a layer, 0 layer violations` (observed now).
- `.dSYM` count in `target/` -> 0 (observed now).
- `NOT RUN:` `cargo test --workspace` (Windows pagefile limit hit on concurrent integration test linking; verified scoped crate suites instead; macOS/Linux CI covers platform-specific `android_env_tests.rs` and `pr_batch_reads_tests.rs`).

## Open Gaps
- Cross-model C4 pre-PR review (`anthropic/claude-opus-5-6`) pending on committed HEAD.
- `node scripts/check-discipline.ts origin/goat2 HEAD` pending right after commit.
- PR creation against `goat2` (Stage 1 Batch/Train; do not merge).
