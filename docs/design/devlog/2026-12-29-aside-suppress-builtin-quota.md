# Suppress Aside built-in subscription quota banners and windows

## Goal

Aside users usually run external provider accounts (e.g. Anthropic, OpenAI) through Aside rather than Aside's built-in Free/Pro subscription. Stop surfacing Aside's built-in weekly quota windows (`Free · Weekly`) as blocking usage-limit banners (`Usage limit reached`), composer `Quota reached` pills, or account/dashboard quota windows across Web, Desktop, Rust client core, and Host (owner rule, 2026-12-29), while keeping real runtime API errors (`request.opened` `kind: "usage_limit"` and failed-run rate limits), Aside auth/readiness probes, spendable add-on credits, diagnostics, and all other providers untouched.

## Baseline & Audit Evidence

- Baseline commit: `52ab93e2ca1a681db721e3935e989062940937d4` (`origin/goat2`, 2026-12-29).
- Root cause across layers:
  1. `crates/goat2-engine-acp/src/probe_aside.rs` (`aside_usage_meta_to_snapshot`) emitted a `ProviderUsageWindow { id: "weekly", kind: Weekly, label: "Free · Weekly", used_percent: 100.0 }` whenever Aside reported built-in subscription weekly usage.
  2. `packages/goat2-client/src/shared/antigravityQuota.ts` (`shownQuotaWindows`, `summaryQuotaWindows`, `quotaWindowsForModel`) only filtered `"antigravity"`, so Aside's built-in weekly window flowed into `apps/web/src/agents/usageSelection.ts` -> `deriveStatusBanners` (`Usage limit reached`) and `deriveComposerUsageThreshold` (`Quota reached`), plus `AccountCardList.tsx`, `UsageSection.tsx`, `accounts.ts`, `threadDetailsQuota.ts`, `ThreadDetailsUsage.logic.ts`, `fleetAccountQuota.ts`, `packages/usage-model/src/limits.ts`, and `packages/shared/src/usageLimits.ts`.
  3. `crates/goat2-client-core/src/domains/usage_queue/usage_ledger.rs` (Rust twin of `shownQuotaWindows`) only checked `is_antigravity_row`, not Aside rows.
  4. Native iOS and Android thread screens only surface runtime `request.opened` (`kind: "usage_limit"`) recovery cards (no proactive composer quota pill/banner), and their Usage Dashboard drops `"aside"` via `UsageProviderKind`.

## Decisions

1. **Defense in depth across Host + Shared TS + Rust Client Core**:
   - **Shared TS (`packages/goat2-client/src/shared/antigravityQuota.ts`)**: `shownQuotaWindows`, `summaryQuotaWindows`, and `quotaWindowsForModel` return `[]` for Aside (`"aside"`, `"aside_acp"`, `"aside-acp"`, trimmed/case-insensitive). This guarantees silence even when talking to an older local or remote Pen 2 host that still emits `Free · Weekly` at 100%.
   - **Web & Shared consumers**: `apps/web/src/agents/usageSelection.ts` also infers `"aside"` when `driver` is omitted on an `aside` / `aside-*` / `aside_*` `providerInstanceId`; `packages/shared/src/usageLimits.ts` (`displayLimitWindows`), `apps/web/src/components/chat/ThreadDetailsUsage.logic.ts` (`hubPool`), `apps/web/src/providers/accounts.ts` (`modelLimited`), and `apps/web/src/usage/fleetAccountQuota.ts` (`countSignedInAccounts`) route through the shared quota filter.
   - **Rust client core (`crates/goat2-client-core/src/domains/usage_queue/usage_ledger.rs`)**: `is_aside_row` mirrors `shownQuotaWindows` and strips built-in quota windows from Aside rows so mixed rows (e.g. `provider: "anthropic", driver: "aside"`) never become `UsageLimitStatus::Blocked`.
   - **Host (`crates/goat2-engine-acp/src/probe_aside.rs`)**: `aside_usage_meta_to_snapshot` no longer emits built-in `weekly` quota windows, preserving only spendable `addOnCredits`. When no spendable add-on credits exist, `check_aside_provider_status_with_usage` emits `ProbeUsageUpdate::Clear` on present `usage` objects (clearing stale cached weekly windows from older host runs) while keeping `ServerProviderState::Ready`, `Authenticated`, `auth.label`, `provider_sources`, `models`, and `/api/providers/aside/diagnostics` intact.
2. **`crates/goat2-host-core/src` untouched (`+0L`)** and **native mobile source trees untouched** (no native UI/runtime change required; mobile inherits protection via `goat2-client-core` and host).
3. **All other providers preserved 100%** (`codex`, `claudeAgent`, `antigravity`, `grok`, `cursor`, `opencode`, `acpRegistry`/MiniMax).

## Active Branches/SHAs

| Branch | Owner (lane/thread) | Scope | Tip SHA (date) |
|---|---|---|---|
| `goat/4cf356d7` | C2 fix lane | Aside built-in quota suppression (TS, Web, Rust core, ACP probe) | `0ea7970765` (code) + devlog update (2026-12-29) |

## Verification Proofs

- **RED-first regressions** verified failing before implementation on:
  - `packages/goat2-client/src/shared/antigravityQuota.test.ts`
  - `packages/shared/src/usageLimits.antigravity.test.ts`
  - `apps/web/src/agents/usageSelection.test.ts`
  - `apps/web/src/threads/StatusBanners.usageLimit.test.ts`
  - `apps/web/src/providers/accounts.test.ts`
  - `apps/web/src/details/threadDetailsQuota.test.ts`
  - `apps/web/src/composer/V1ThreadComposer.test.tsx`
  - `crates/goat2-client-core/src/domains/usage_queue/tests_usage.rs` (`aside_limits_suppress_builtin_subscription_windows`)
  - `crates/goat2-engine-acp/src/probe_aside_tests.rs` (`aside_usage_meta_to_snapshot_suppresses_weekly_windows_and_keeps_spendable_credits`)
- **GREEN after implementation** (commit `0ea7970765fd129f7090a2d88daafd63bd663700`):
  - `pnpm --filter @goat2/client exec vitest run src/shared/antigravityQuota.test.ts` (4/4)
  - `pnpm --filter @goat2/shared exec vp test run src/usageLimits.antigravity.test.ts` (2/2)
  - `pnpm --filter @goat2/usage-model exec vitest run src/limits.test.ts` (17/17)
  - `pnpm --filter @goat2/web exec vitest run ...` (13 test files, 175/175)
  - `pnpm --filter @goat2/client typecheck && pnpm --filter @goat2/shared typecheck && pnpm --filter @goat2/usage-model typecheck && pnpm --filter @goat2/web typecheck` (exit 0)
  - `cargo test -p goat2-client-core --lib domains::usage_queue` (23/23)
  - `cargo test -p goat2-engine-acp --lib probe::` (70/70)
  - `cargo clippy -p goat2-client-core -p goat2-engine-acp --tests -- -D warnings` (exit 0)
  - `cargo fmt --all --check` (exit 0)
  - `pnpm check:parity` (0 findings)
  - `node scripts/check-discipline.ts origin/goat2 HEAD` (`discipline: 0 finding(s)`)
- **Code C-Gate Review R1**: **PASS** (0 P0, 0 P1; 3 P2, 1 P3 fix-forward) on `0ea7970765fd129f7090a2d88daafd63bd663700` by independent reviewer (`antigravity-3`, `gemini-4-neon`, `high`, `thr_9e536f7db1f3a8e6c6f18058637b8cdf`).

## Open Gaps

- NOT RUN: full workspace `cargo test --workspace`, live browser Playwright screenshot capture, and native Xcode / Gradle builds (no native mobile files modified; targeted package/crate suites and typechecks cover every changed boundary).
- Non-blocking fix-forward items from C-Gate R1 (P2/P3):
  - P2: `usage_ledger.rs` mixed-row explicit `status: "blocked"` override and suffixed `providerInstanceId` (`aside-2`) without `driver`.
  - P2: `scheduler.status` (`crates/goat2-host-ports/src/mcp/scheduler_status.rs`) and CLI `provider list` (`crates/goat2-host-cli/src/cli/output/provider.rs`) when talking to an older remote peer still emitting weekly windows.
  - P2: `packages/shared/src/usageLimitsBoard.ts` (`limitBoard` currently has 0 production callers in `apps/`).
  - P3: `apps/web/src/agents/usageSelection.ts` `ASIDE_INSTANCE` colon separator (`aside:2`) and empty-string `driver` fallback.
