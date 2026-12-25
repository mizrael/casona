# Dependencies

- Rule: take the latest stable release of everything (crates, Python, npm, images, actions), majors included. Stay behind only when the latest has a known security advisory, or is genuinely incompatible: a build or test failure that small, correct changes can't fix, or a hard pin by another dependency. Every hold is listed below with its reason and exit condition, and has a version-specific Dependabot ignore; no blanket major ignores.
- Bar: a third-party dependency must be maintained (release or commit in the last 12 months, not archived or deprecated), have no open advisory for the pinned version, carry a known licence, and be pinned exactly (lock with hashes, image digest, action SHA).
- A PR adding a dependency lists the evidence in its description (latest release and commit dates, advisories checked, licence, pin); the PR template has a checkbox. CI audits every PR, so a new package with a known advisory fails.
- Upgrading: one ecosystem at a time, running that area's build, lint, typecheck and tests after each; read the changelog of every major for changes that affect us.
- Dependabot (`.github/dependabot.yml`): weekly version PRs for cargo, pip, npm, docker, docker-compose and actions, minor and patch grouped per ecosystem, majors as separate PRs; security updates as separate PRs. Repo alerts and automated security fixes cover only cargo, pip and npm; images and SHA-pinned actions get version PRs only, so check their advisories when reviewing (e.g. `grype` on images).
- Pip majors: Dependabot widens the range in `pyproject.toml` and `requirements.in` but can leave the lock on the old version. If CI's `pip check` or tests fail on such a PR, re-lock by hand (command below).
- Rust: `core/Cargo.lock`, built with `--locked`. CI runs `cargo audit` (prebuilt cargo-audit via `taiki-e/install-action`, sha256-checked).
- Python images: each plugin has `requirements.in` (same `>=current,<next major` ranges as `pyproject.toml`) and a hash-locked `requirements.txt`, the only exact pin. Ranges make Dependabot (`increase-if-necessary`) re-lock via pip-compile, updating transitive deps and hashes; `==` in `pyproject.toml` would make it edit the lock in place. Re-lock on Linux with the plugins' Python: `docker run --rm -v "$PWD/plugins":/p -w /p python:3.15-slim sh -c 'pip install pip-tools==7.7.0 && pip-compile --upgrade --generate-hashes --allow-unsafe --strip-extras --no-header -o <plugin>/requirements.txt <plugin>/requirements.in'`.
- Python version: plugin images, dev compose, CI `python-version` and `requires-python` move together (locks are compiled for that version only); a Dependabot PR for the `python` image needs the other two bumped in the same PR.
- The build stage installs hatchling from the hash-locked `plugins/build-requirements.txt` and builds wheels with `--no-build-isolation`, so pip never fetches an unpinned build backend. The runtime stage installs the wheels with `--no-deps`, then `pip check` fails the build if `pyproject.toml` and `requirements.in` drift.
- Python runtime images run `apt-get upgrade`: Debian fixes OpenSSL and other packages before the python image is rebuilt. Base image digest stays pinned.
- Node plugins (`plugins/` npm workspace): exact versions in each `package.json`, `package-lock.json` with integrity hashes, `npm ci --ignore-scripts`.
- `plugins/package.json` overrides uuid to 11.1.1 (GHSA-w5hq-g745-h8pq) under aws-iot-device-sdk-v2's `^8.3.2`; it only calls `v4()`, unchanged in 11.x. `npm ls` calls it invalid; `npm ci` accepts it.
- Node: one LTS line across the build images, `distroless/nodejs<N>` runtime, CI `node-version`, `engines` and `@types/node`; a major moves all of them in one PR, once it is LTS and has a distroless image.
- CI tools are hash-locked too: `plugins/ci-requirements.txt` (ruff, pip-audit) installs into its own venv, `plugins/test-requirements.txt` (pytest) into the test env; Scorecard flags any `pip install` without `--require-hashes`. Re-lock both with the command above.
- CI builds each Python plugin like its image (wheels with locked hatchling, lock with `--require-hashes`, wheels with `--no-deps`, `pip check`), then runs its tests; a Dependabot PR that breaks a lock fails there.
- CI audits: `cargo audit`, `pip-audit --require-hashes` once per lock (locks pin different versions), `npm audit --omit=dev --audit-level=high` for `web/` and `plugins/`. CI also runs nightly (06:00 UTC) to catch new advisories against unchanged locks.
- Image scan: CI builds every image (`plugins/*/Dockerfile` found automatically) on PRs, main pushes and nightly, and scans it with Grype (`anchore/scan-action`, pinned via `grype-version`); fixable high or critical CVEs fail. No secrets, so fork PRs scan too. Dependabot doesn't alert on OS packages in SHA-pinned images.
- The scanner image copies the `grype` binary from `anchore/grype:<ver>@sha256` onto pinned Alpine; keep that version equal to CI's `grype-version` (ci.yml, release.yml), so the app and CI agree. The installer is `docker:<ver>-cli@sha256` plus Alpine's socat, jq and openssl, without buildx (fewer Go binaries to patch; Compose falls back to the classic builder for source checkouts).
- go2rtc, Mosquitto, the installer and the scanner are rebuilt from their pins in `deploy/images/<name>/Dockerfile` with `apk upgrade` (Alpine ships fixes before upstream); compose builds them (`pull_policy: build`), `mqtt-user.sh` uses `casona-mosquitto`, and `local-image` scans them with the plugins.
- `.github/grype-allowlist.yaml` holds CVEs a rebuild can't fix: one rule per CVE, package and version, with a reason; a bump changes the version, so stale rules stop matching. Delete rules once fixed.
- `third-party-image` fails on other third-party `image:`s in `deploy/docker-compose.yml` (none today) and only warns on every `FROM` and `docker-compose.dev.yml` image, which never reach production.
- Two looping scan jobs, not one per image: each Grype run re-downloads its DB.
- Images: every `FROM` and third-party compose `image:` is pinned by tag and digest. First-party services set `pull_policy: build`, so compose builds from the pinned Dockerfiles instead of pulling the mutable `ghcr.io/mizrael/*` tags. Bump with `docker buildx imagetools inspect <image:tag>`.
- Fuzzing: cargo-fuzz targets in `core/fuzz` (backup open and import, plugin manifest, plugin MQTT messages) run under ClusterFuzzLite (`fuzz.yml`): 10 min on PRs touching core, 1 h weekly. Its lock is audited and Dependabot-tracked.
- The fuzz image pins base-builder-rust by digest but installs a dated nightly, since the bundled 2025 one is older than sqlx's MSRV; bump both together. The ClusterFuzzLite actions run their own `:v1` images, which the SHA pin doesn't cover. `third-party-image` skips this build-only image.
- `build.sh` replaces OSS-Fuzz's sanitizer `CFLAGS`, so C code (SQLite, aws-lc) builds uninstrumented: `cc` applies `CFLAGS` to host builds too, and the instrumented SQLite in the sqlx-macros proc macro fails to load (`__sancov_lowest_stack`). The fuzzed code is Rust.
- Actions are pinned to commit SHAs of their latest release; dtolnay/rust-toolchain is pinned to its `stable` branch head. `persist-credentials: false` on checkout.
- mysa: `amazon-cognito-identity-js` is pinned to mysa-js-sdk's exact dependency so both resolve to one copy (auth sets the SDK's private Cognito fields). A test fails if the copies diverge. The `>6.3.20` ignore also blocks Dependabot security PRs: on an advisory, upgrade mysa-js-sdk (or wait for it) and bump both together.

## Holds

| Dependency | Held at | Latest | Reason | Exit condition |
|---|---|---|---|---|
| typescript (`web/`) | 5.9 | 7.0 | openapi-typescript 7.13 peer is `^5.x` | openapi-typescript accepts TS 6 or later; then follow the `plugins/` row |
| typescript (`plugins/`) | 6.0 | 7.0 | typescript-eslint 8.75 peer `<6.1.0`; TS 7 has no JS API, so vue-tsc fails (`ERR_PACKAGE_PATH_NOT_EXPORTED`) | typescript-eslint, openapi-typescript and vue-tsc support TS 7 |
| amazon-cognito-identity-js | 6.3.20 | 10.0 | mysa-js-sdk 3.5.0 pins it exactly | mysa-js-sdk moves to a newer version; bump both together |
| uuid (override) | 11.1.1 | 14.0 | aws-iot-device-sdk-v2 `require`s it; 12+ is ESM-only | aws-iot-device-sdk-v2 depends on a fixed uuid; then drop the override |
| zeep (tapo) | 4.3.3 | 5.0.0 | onvif-zeep-async 4.3.0 requires `<5.0.0`. CVE-2026-150361 is ignored in `ci.yml` and the Grype allowlist: it affects WS-Security signature verification, which tapo never uses and which needs `xmlsec`, not in the lock | onvif-zeep-async allows zeep 5 (its PR 315); then re-lock and drop both ignores |
| node, @types/node | 26 | 26 (27 is alpha) | 27 is Current until LTS on 2027-10-20; distroless ships LTS lines only; Dependabot ignores 27.x | 27 reaches LTS and `distroless/nodejs27` exists; then drop both 27.x ignores |

## Known gaps

- python-kasa is GPL-3.0 (discovery, and tapo for plugs and hubs; accepted by the owner); defusedxml has had no release since 2021.
- `third-party-image` fixable high CVEs (2026-12-17): every image is on its latest tag and digest; fixes await upstream rebuilds (Alpine/Debian packages, Go stdlib/x/net in pebble and mediamtx, npm's bundled tar 7.5.22, which needs tar 8). Shipped images are distroless or run `apk`/`apt-get upgrade`, and `local-image` gates them. Dev `fake-resideo` uses `-slim-trixie` to drop ImageMagick/libde265. Exit: Dependabot digest bumps.
- go2rtc 1.11.0 still ships golang.org/x/net 0.63.0 (GO-2026-7051, allowlisted); take the next go2rtc release.
- Scorecard (`scorecard.yml`) runs on main pushes and weekly; `publish_results: true` feeds the README badge and needs `id-token: write`, SARIF goes to code scanning. Workflow is `read-all`; write scopes sit on the job, as publishing requires.
- CodeQL is GitHub default setup, so its badge uses the `github-code-scanning/codeql` workflow.
