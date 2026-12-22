[![CI](https://github.com/mizrael/casona/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/mizrael/casona/actions/workflows/ci.yml?query=branch%3Amain)
[![CodeQL](https://github.com/mizrael/casona/actions/workflows/github-code-scanning/codeql/badge.svg)](https://github.com/mizrael/casona/actions/workflows/github-code-scanning/codeql)
[![Release](https://img.shields.io/github/v/release/mizrael/casona)](https://github.com/mizrael/casona/releases/latest)
[![License](https://img.shields.io/badge/license-GPL--3.0--or--later-blue)](docs/licensing.md)
[![OpenSSF Scorecard](https://api.scorecard.dev/projects/github.com/mizrael/casona/badge)](https://scorecard.dev/viewer/?uri=github.com/mizrael/casona)
[![OpenSSF Best Practices](https://www.bestpractices.dev/projects/18489/badge)](https://www.bestpractices.dev/projects/18489)

# Your home, your data, your control.

Casona is free and open source. It runs on your own hardware, without mandatory cloud accounts, subscriptions or external dependencies for core functionality.

Casona is a self-hosted home automation hub. Once installed, dashboards, automations and [ESPHome](docs/integrations/esphome.md) device control work on your home network without internet access. Optional integrations such as [Mysa](docs/integrations/mysa.md) and [Resideo](docs/integrations/resideo.md) use vendor accounts and cloud services.

![Casona home dashboard with rooms and devices](docs/images/home.webp)
## Install

On a **fresh host**, copy the single command from the latest [published release](https://github.com/mizrael/casona/releases) and run it. It checks the archive's SHA-256, pulls digest-pinned images from GHCR and prints the address, certificate fingerprint and setup code.

You need Linux x86-64, or Docker Desktop for Mac with Linux/amd64 support and host networking enabled; Docker with Compose v2.24+; `sh`, `curl`, `tar`, `openssl` and `nc`; and at least 1 GiB free for data. Keep TCP 8443 on a trusted LAN and 1884 on loopback; don't forward either port.

Next: [Getting started](docs/getting-started.md).

## Documentation

[docs/](docs/README.md): setup, everyday use, integrations, settings, troubleshooting and writing your own integration.

## Licensing

GPL-3.0-or-later by default; the plugin SDKs, the Hello World example and the plugin and API schemas are Apache-2.0. Details, contributing and name use: [docs/licensing.md](docs/licensing.md).
