# Contributing

```bash
git config core.hooksPath .githooks
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release
```

CI also runs the tests on macOS and Windows, checks the oldest supported Rust and the dependencies, builds the docs, the page and the package, and audits the presets.

- Changes go through a pull request, one topic each. Open an issue first for a large one.
- A bug fix needs a test that fails without it.
- A new module needs a test of what it does to the signal.
- New presets are added by the maintainer only, to keep the set small and even. A patch works without being in it: keep yours in your own repository. A fix to a preset is welcome.
- A change of sound needs the numbers before and after.
- Do not commit audio or code under a copyleft licence.
- A change a user notices adds a line to `CHANGELOG.md`.

## Commit messages

Pull requests are squashed. Their titles, and the commits in them, follow [Conventional Commits](https://www.conventionalcommits.org):

```
feat(sampler): add velocity layers
fix(pluck): keep the pitch during a bend
docs: document the patch format
```

- Types: `feat`, `fix`, `perf`, `refactor`, `docs`, `test`, `build`, `ci`, `chore`. `!` before the colon marks a breaking change.
- The scope is optional: a module, or `cli`, `mcp`, `web`, `presets`.
- Start with a verb in the imperative, in lower case, without a full stop, under 72 characters.

## AI-assisted contributions

Welcome, under the same rules. You are the author: read and understand the change, run the checks, listen to it if the sound changed, and answer the review yourself. Notes for the agent are in [AGENTS.md](AGENTS.md).

## Licence

Contributions are licensed under MIT or Apache-2.0, at the user's option, like the rest of the project.
