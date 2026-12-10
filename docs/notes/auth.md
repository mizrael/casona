# Auth

- Passwords: Argon2id defaults, min 12 chars. Unknown users still run a verify against a dummy hash to keep timing flat.
- Sessions and tokens are 32 random bytes; only SHA-256 digests are stored. Tokens are prefixed `csn_`.
- Cookie `__Host-casona`: Secure, HttpOnly, SameSite=Strict, Path=/, 30-day fixed expiry. SameSite=Strict is the CSRF defence.
- Rate limits are in-memory per client IP, failures only: login 5/min, bearer 20/min. Behind Docker's userland proxy all clients may share one IP.
- WS with cookie requires `Origin` == `https://<Host>` exactly; bearer clients need no Origin. Open sockets are not closed on logout or token revocation.
