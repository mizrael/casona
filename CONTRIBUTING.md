# Contributing

Open a pull request against `main`. CI (build, lint, tests, audits, image scan, fuzzing) must pass before it merges.

- Add tests for new behaviour and for every bug fix.
- Keep the existing checks clean: `cargo fmt`, `cargo clippy -- -D warnings`, `ruff`, `npm run lint` ([Developers](docs/developers/README.md)).
- Record design decisions in the [architecture notes](docs/notes/README.md).
- New dependencies follow the [dependency rules](docs/notes/dependencies.md).
- Sign off each commit (`git commit -s`); see [Licensing](docs/licensing.md).
- Coding agents follow [AGENTS.md](AGENTS.md). Describe work for them with the [Agent task](https://github.com/mizrael/casona/issues/new?template=agent-task.md) issue template.
- Bugs and ideas: [issues](https://github.com/mizrael/casona/issues). Vulnerabilities: privately, per [SECURITY.md](SECURITY.md).
