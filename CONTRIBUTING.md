# Contributing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test --release
```

- A new module needs a test of what it does to the signal.
- A new instrument is a JSON file in `presets/`, no code.
- A change of sound needs the numbers before and after.
- Do not commit audio or code under a copyleft licence.
- Changes go through a pull request, not straight to `main`.
- Commit messages follow [Conventional Commits](https://www.conventionalcommits.org).
