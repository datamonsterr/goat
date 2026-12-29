//! The one HTTP client native forge providers use. It holds the transport rules by construction:
//!
//! 1. Redirects are never followed: a 3xx answer (other than a conditional 304) is an error, so a
//!    credential header never travels to a `Location` the provider chose.
//!    A read built with [ForgeRequest::manual_redirects] gets the 3xx back as a response instead;
//!    the client still never follows it, and a caller that does builds a new request itself.
//! 2. A mutation (`POST`, `PUT`, `PATCH`, `DELETE`) is sent at most once. A transport failure after
//!    the connection opened, a timeout, an unreadable answer, or any answer other than 2xx or 4xx
//!    (a redirect, a 5xx) is [ForgeHttpError::UnknownOutcome]; only a failure to connect (nothing
//!    was sent) is a plain [ForgeHttpError::Transport]. reqwest's own retry policy is turned off.
//! 3. `GET`/`HEAD` may retry a bounded number of times ([MAX_READ_RETRIES]) on transport failures
//!    and 500/502/503/504, and a conditional `GET` reuses its ETag: a `304 Not Modified` answer is
//!    served from the cache, keyed by the whole credential identity, the URL and the request's
//!    headers. A mutation under a credential drops that credential's cached reads, and a read that
//!    overlapped such a mutation neither publishes nor serves a cached body.
//! 4. With a [QuotaGuard] every attempt is admitted against the provider's quota: a 10% reserve
//!    for interactive requests and a canary that fails closed when the quota cannot be read.
//! 5. Secrets never reach `Debug`, `Display` or tracing: tokens live in [zeroize::Zeroizing]
//!    buffers, header values are marked sensitive, errors carry no strings, and request `Debug`
//!    shows no query, header value or body. Every request URL must stay on the client's origin.
//! 6. A request under a [DispatchFence] (its own, [ForgeRequest::fence], or the dispatch's ambient
//!    one, [fenced]) passes it right before every attempt and again inside the connector, once
//!    DNS, connect, proxy and TLS are done and before the request is written (`http/fence.rs`
//!    holds the exact remaining window). A fenced mutation always opens its own connection, so no
//!    pooled connection freed during that wait can carry it unchecked; a fenced read may reuse a
//!    pooled connection (a connection freed while it waited for a new one can carry it without the
//!    connector check) and so passes the fence again once answered, and its answer is dropped and
//!    never cached when the fence no longer holds. A refused fence is [ForgeHttpError::Fenced]:
//!    nothing was written, never an unknown outcome.

mod client;
mod conditional;
mod fence;
mod quota;
mod response;
mod types;

pub use client::ForgeHttpClient;
pub use fence::fenced;
pub use quota::{
    DEFAULT_UNVERIFIED_COOLDOWN_MS, QuotaGuard, QuotaHeaders, QuotaPermit, QuotaPriority,
    QuotaSnapshot, ResetKind, reserve_floor,
};
pub use response::ForgeResponse;
pub(crate) use response::{now_ms, retry_after_value};
pub use types::{
    ForgeAuth, ForgeHttpConfig, ForgeHttpError, ForgeMethod, ForgeRequest, MAX_READ_RETRIES,
};
