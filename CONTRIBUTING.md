# Contributing

```bash
git config core.hooksPath .githooks
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release
```

- Changes go through a pull request, one topic each. Open an issue first for a large one.
- A bug fix needs a test that fails without it.
- A new module needs a test of what it does to the signal.
- A new instrument is a JSON file in `presets/`, no code; `autosynth audit` finds no fault in it.
- A change of sound needs the numbers before and after.
- Do not commit audio or code under a copyleft licence.
- A change a user notices adds a line to `CHANGELOG.md`.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org).

## AI-assisted contributions

Welcome, under the same rules. You are the author: read and understand the change, run the checks, listen to it if the sound changed, and answer the review yourself. Notes for the agent are in [AGENTS.md](AGENTS.md).

## Licence

Contributions are licensed under MIT or Apache-2.0, at the user's option, like the rest of the project.
