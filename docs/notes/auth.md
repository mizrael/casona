# Auth

- Passwords: Argon2id defaults, min 12 chars. Unknown users still run a verify against a dummy hash to keep timing flat.
- Sessions and tokens are 32 random bytes; only SHA-256 digests are stored. Tokens are prefixed `csn_`.
- Cookie `__Host-casona`: Secure, HttpOnly, SameSite=Strict, Path=/, 30-day fixed expiry. SameSite=Strict is the CSRF defence; logout only clears the cookie when the request carried it.
- User and token ids use AUTOINCREMENT so a deleted id is never reused by a new account.
- Rate limits are in-memory per client IP: login reserves an attempt before verifying (5/min, refunded on success), bearer counts failures (20/min). At most 4 Argon2 operations run at once. Behind Docker's userland proxy all clients may share one IP.
- WS with cookie requires `Origin` == `https://<Host>` exactly; bearer clients need no Origin. Sockets recheck their session or token every 30 s and close once it is gone.
