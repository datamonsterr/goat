# Cloud Auth OAuth Callback Canonicalization & Safe FFI Diagnostic Reasons

## Goal
Align Rust `goat2-client-core` OAuth callback validation with iOS `CloudOAuthCallbackVerifier` for two benign browser/server redirect artifacts (bare empty `#` fragment and exact trailing `/callback/` slash) while remaining strictly fail-closed on non-empty fragments, extra path segments, control characters, userinfo, ports, and duplicate parameters; and preserve a fixed, static allowlist of non-secret diagnostic failure categories across the UniFFI `FfiCloudAuthError::InvalidCallback` boundary.

## Baseline & Audit Evidence
- Baseline commit: `2123945b075ace082fb868b45d768a415a0eab23` (`origin/goat2`, 2026-12-29).
- Reported trigger: Opus 5.6 audit (`thr_99a3ceded9044eea98f719130681bcae`) identified two gaps between Rust SSOT and iOS `CloudOAuthCallbackVerifier`:
  1. Observed by reading `crates/goat2-client-core/src/cloud_auth/validator.rs:364-370` (at `2123945b075`): `validate_oauth_callback` rejected `parsed.fragment().is_some()` (including bare empty `#`) and required exact `parsed.path() == expected.path()` (rejecting `/callback/`), whereas `apps/mobile-ios/Sources/Core/Auth/LiveCloudAccountClient.swift:32-46` canonicalizes both benign artifacts.
  2. Observed by reading `crates/goat2-client-ffi/src/cloud_auth_ffi/types.rs:63-65` (at `2123945b075`): `From<CloudAuthError> for FfiCloudAuthError` collapsed every `CloudAuthError::InvalidCallback { .. }` to `SAFE_INVALID_CALLBACK = "invalid OAuth callback URL"`, erasing diagnostic failure categories (`invalid_session_params`, `malformed_url`, `redirect_mismatch`, `unexpected_fragment`, `duplicate_param`, `missing_state`, `state_mismatch`, `provider_denied`, `missing_code`, `invalid_code_format`).
  3. Observed during RED→GREEN test execution: `crates/goat2-client-core/src/cloud_auth/validator.rs:442-455` (at `2123945b075`) called `.trim()` on the decoded authorization code before `has_control_char(&raw_code)`, allowing percent-encoded trailing/leading control characters (e.g. `%0A`, `%0D`) to be stripped rather than rejected. Also `Url::parse` silently strips ASCII tab/newline unless `has_control_char` is checked before parsing.

## Decisions
- **Closed static error code enum (`OAuthCallbackErrorCode`):** Added `OAuthCallbackErrorCode` in `crates/goat2-client-core/src/cloud_auth/types.rs` with 10 static snake_case codes (`invalid_session_params`, `malformed_url`, `redirect_mismatch`, `unexpected_fragment`, `duplicate_param`, `missing_state`, `state_mismatch`, `provider_denied`, `missing_code`, `invalid_code_format`) and `CloudAuthError::invalid_callback(code)`. Preserves the existing `CloudAuthError::InvalidCallback { reason: String }` and `FfiCloudAuthError::InvalidCallback { reason: String }` shapes with zero UniFFI ABI/binding breakage.
- **Strict FFI static allowlist (`safe_invalid_callback_reason`):** In `crates/goat2-client-ffi/src/cloud_auth_ffi/types.rs`, mapped `OAuthCallbackErrorCode::from_reason(&reason)` exhaustively to compile-time `&'static str` constants (`"invalid OAuth callback URL: <category>"`). Any unrecognized `reason` collapses fail-closed to `"invalid OAuth callback URL"` so raw URLs, query parameters, codes, or state can never cross FFI.
- **Benign redirect canonicalization + control-char hardening:** In `crates/goat2-client-core/src/cloud_auth/validator.rs`, allowed `parsed.fragment() == Some("")` (rejecting any non-empty fragment with `unexpected_fragment`) and `parsed.path() == "/callback/"` when `expected.path() == "/callback"` (keeping `is_allowed_oauth_redirect_uri` strict on `/callback` without trailing slash). Rejected empty/control-char inputs in `is_allowed_oauth_redirect_uri` and `validate_oauth_callback` prior to `Url::parse`, and checked `has_control_char` on the untrimmed authorization code prior to `.trim()`.

## Active Branches/SHAs
| Branch | Owner (lane/thread) | Scope | Tip or landed SHA (date) |
|---|---|---|---|
| `feat/cloud-auth-oauth-callback-canonicalization-and-reasons` | `thr_a325f2f2399d4ea383fde3c5a3229a9d` | `crates/goat2-client-core/src/cloud_auth/{types,validator,tests}.rs`, `crates/goat2-client-ffi/src/cloud_auth_ffi/{types,tests}.rs`, devlog | Pending commit / pre-PR review (2026-12-29) |

## Verification Proofs
- **RED (pre-fix, on working tree over `2123945b075`):**
  - `RUST_TEST_THREADS=4 cargo test --locked -p goat2-client-core -p goat2-client-ffi oauth_callback` -> FAILED (observed): `cloud_auth::tests::oauth_callback_canonicalizes_benign_artifacts_and_emits_distinct_safe_reasons` failed on bare `#` with `InvalidCallback { reason: "callback URL did not match allowlisted redirect URI" }`.
  - `RUST_TEST_THREADS=4 cargo test --locked -p goat2-client-ffi verify_oauth_callback_canonicalizes_artifacts_and_preserves_safe_static_reasons` -> FAILED (observed): failed on bare `#` with `InvalidCallback { reason: "invalid OAuth callback URL" }`.
- **GREEN (post-fix, working tree prior to commit):**
  - `cargo fmt --all -- --check` -> PASS (exit 0).
  - `cargo clippy --locked --all-targets -p goat2-client-core -p goat2-client-ffi -- -D warnings` -> PASS (exit 0, 0 warnings).
  - `RUST_TEST_THREADS=4 cargo test --locked -p goat2-client-core -p goat2-client-ffi` -> PASS (exit 0; 948 `goat2-client-core` unit tests + all integration tests + all `goat2-client-ffi` unit/integration tests including Swift/Kotlin UniFFI binding checks passed, 0 failed).
  - `ls target/debug/deps/*.dSYM 2>/dev/null | wc -l` -> `0`.
  - `pnpm check:ratchets` -> PASS (exit 0).
  - `python3 scripts/check-layers.py --manifests` -> PASS (`check-layers: ok, 80 crates, 0 without a layer, 0 layer violations`).
- **NOT RUN:** Whole-workspace `cargo test --workspace` (scoped to changed crates `goat2-client-core` and `goat2-client-ffi` per lane brief); mobile native iOS/Android builds (`apps/` untouched); `node scripts/check-discipline.ts origin/goat2 HEAD` and Cross-Model C4 Pre-PR Review pending initial commit.

## Open Gaps
1. Commit changes, run `node scripts/check-discipline.ts origin/goat2 HEAD`, and run Cross-Model C4 Pre-PR Review (`codex` / `anthropic/claude-opus-5-6` `high`, `runtimeMode: "full-access"`).
2. Address any P0/P1 findings (if any), re-verify fresh on final HEAD, update this devlog with final commit SHA and review verdict, push branch, open PR against `goat2` (Stage 1: do not merge), and send `origin.report`.
