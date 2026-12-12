# Auth

- Passwords: Argon2id defaults, min 12 chars. Unknown users still run a verify against a dummy hash to keep timing flat.
- Sessions and tokens are 32 random bytes; only SHA-256 digests are stored. Tokens are prefixed `csn_`.
- Cookie `__Host-casona`: Secure, HttpOnly, SameSite=Strict, Path=/, 30-day fixed expiry. Logout only clears the cookie when the request carried it.
- User and token ids use AUTOINCREMENT so a deleted id is never reused by a new account.
- Rate limits are in-memory per client IP: login reserves an attempt before verifying (5/min, refunded on success), bearer counts failures (20/min). At most 4 Argon2 operations run at once. Behind Docker's userland proxy all clients may share one IP.
- CSRF: SameSite is site-scoped, so a sibling subdomain could still forge requests. Every `/api/v1` request except GET/HEAD, unless it has a `Bearer` header and no session cookie (so cookie calls, login, logout), needs `Origin` == `https://<Host>` exactly, else 403 (`require_same_origin` middleware). Bearer clients need no Origin.
- WS with cookie requires the same Origin check. Sockets recheck their session or token every 30 s and close once it is gone.
- OAuth setup: a `redirect` reply gets a fresh 32-byte `state` (any plugin `state` is dropped) and must be https. `GET /api/v1/setup/callback` is unauthenticated, since the SameSite=Strict cookie isn't sent on the cross-site return. It only matches an unexpired waiting flow by `state`, clears that `state` (single use), stores the code (max 2 KiB) and 303s to the SPA, which finishes with `POST /setup/{flow}` from the same session. A provider error drops the flow.
- First run: with no users, `serve` prints a setup code (16 Crockford base32 characters, 80 bits) to the container log only; core keeps its SHA-256 in memory. `POST /first-run/admin` and first-run inspect/restore need it in `X-Casona-Setup-Code`, checked before the body is read, under the same per-IP limiter as uploads. It is cleared once an admin exists or a restore commits; a restart prints a new one. The admin insert is `INSERT … WHERE NOT EXISTS (SELECT 1 FROM users)`, so a race (or `core user add`) gets 409.
