# Releasing

One package, `autosynth-audio`, on crates.io and PyPI; the command and the Rust library are `autosynth`. A tag `v*` starts [`release.yml`](../.github/workflows/release.yml): tests, programs and wheels for five systems, a draft release on GitHub. Nothing goes to a registry until you approve it. No tokens are stored in the repository.

## Once

1. GitHub, Settings → Environments: create `crates-io` and `pypi`. In each, set yourself as required reviewer, leave "Prevent self-review" off, and under "Deployment branches and tags" allow only the tags `v*` and turn off "Allow administrators to bypass configured protection rules". Without the reviewer a job publishes without asking.
2. PyPI: an account with two-factor login. Account → Publishing → pending publisher for GitHub: project `autosynth-audio`, owner `sit3kk`, repository `autosynth`, workflow `release.yml`, environment `pypi`. This does not reserve the name; the first upload does.
3. crates.io: log in with GitHub and confirm an e-mail address. The first version needs a token and goes up by hand, see below.

## The first version on crates.io

Tag as in the next section and wait for the draft. Do not approve `crates-io` yet. Then:

```bash
git checkout v0.1.0
cargo login      # a token from crates.io, scope publish-new, short expiry
cargo publish --locked
cargo logout
```

Delete the token on crates.io. In the crate's Settings → Trusted Publishing add GitHub: owner `sit3kk`, repository `autosynth`, workflow `release.yml`, environment `crates-io`. Then approve `crates-io`: the job finds the version and ends. From the next version on it publishes by itself.

## Each version

1. In a pull request: the version in `Cargo.toml`, `cargo check` for `Cargo.lock` and `cargo check --manifest-path web/Cargo.toml` for `web/Cargo.lock`, and in `CHANGELOG.md` the section headed `## 0.1.0`. For the first version also the install commands in `README.md`: the package carries it, and a published version cannot be changed.
2. After the merge, with a green CI on `main`:

   ```bash
   git checkout main && git pull
   git tag v0.1.0 && git push origin v0.1.0
   ```

3. Try the files of the draft release. `SHA256SUMS` has their sums. The programs are not signed: macOS and Windows warn about one downloaded with a browser.
4. In the run, approve `crates-io` and `pypi`.
5. Publish the draft.

When a job fails before anything is published, delete the draft and the tag, fix it and tag again. When one registry has the version and the other failed, use "Re-run failed jobs", not "Re-run all jobs", which builds the files anew. If the fix needs a change in the code, take the next version: neither registry takes a version twice.

## Taking a version back

```bash
cargo yank autosynth-audio@0.1.0          # --undo reverts it
```

PyPI: Manage project → Releases → Options → Yank. A yanked version is not chosen for new installs, but stays for those that pin it. Then release a fix, and say so in the release on GitHub.

## Not done: the MCP registry

It needs a `server.json` that names the package, and as proof of ownership a line `mcp-name: io.github.sit3kk/autosynth` in the README of the published package. For crates.io the line must be visible, as HTML comments are stripped there ([rules](https://github.com/modelcontextprotocol/registry/blob/main/docs/modelcontextprotocol-io/package-types.mdx)).
