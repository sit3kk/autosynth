# Contributing

```bash
git config core.hooksPath .githooks
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo test --release
```

- Changes go through a pull request, one topic each. Open an issue first for a large one.
- A bug fix needs a test that fails without it.
- A new module needs a test of what it does to the signal.
- A new instrument is a JSON file in the folder of its kind in `presets/` and a line in `src/presets.rs`; `autosynth audit` finds no fault in it.
- A change of sound needs the numbers before and after.
- Do not commit audio or code under a copyleft licence.
- A change a user notices adds a line to `CHANGELOG.md`.

## CI for browser and documentation changes

Pull requests limited to the browser UI, its JavaScript tests and documentation run the web tests, Rust documentation examples, lint, dependency, packaging and minimum Rust version checks. Native test matrices, plugin bundles and preset audits run for all other pull requests and every push to `main`.

The [CI workflow](.github/workflows/ci.yml) lists the eligible paths. Changes to `docs/format.md` run the full suite because the CLI and MCP server embed it.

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
