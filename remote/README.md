# autosynth over HTTP

The MCP server of `autosynth mcp` for a Cloudflare Worker, for clients that take the address of a server instead of a program. It has the same tools, from [`src/mcp.rs`](../src/mcp.rs). A render gives links to an MP3 and a WAV file, and a client that shows [MCP Apps](https://modelcontextprotocol.io/extensions/apps) gets a player.

It is not hosted yet. On your own machine `uvx autosynth-audio mcp --out DIR` has the same tools without the limits of this server.

## How it works

`src/lib.rs` compiles the tools and an MP3 encoder to WebAssembly. `worker/` is the script around it, without dependencies:

| File | |
|---|---|
| `server.js` | `POST /mcp`, and the sounds under `/s/` |
| `engine.js` | One WebAssembly instance, used again for each call; `src/room.rs` keeps its memory whole |
| `turn.js` | One check, render or audit at a time in an instance of the Worker, as they share its 128 MB |
| `budget.js` | Seconds of work of the whole server, in a Durable Object |

The files go to an R2 bucket under a random name of 128 bits. Anyone with the link can open it. The link ends after 24 hours; a rule of the bucket removes the file.

There is no sign-in and no session. A patch reaches no file and no address: the server has no recordings for a `sampler`, and a name is letters, digits, `.`, `_` and `-`.

## Limits

| | Here | Engine |
|---|---|---|
| Estimated work of a render | 8 s | 60 s |
| Working buffers, estimated | 60 MB | the modules, 512 MB |
| Memory of the WebAssembly | 76 MiB | |
| Length of a render | 30 s | |
| Sample rate | 22.05, 24, 32, 44.1 or 48 kHz | 22.05 to 192 kHz |
| A message | 64 KiB, 3000 objects and lists | 512 KiB |
| Processor time of a request | 30 s | |
| Checks, renders and audits of an address | 30 a minute | |
| Requests of an address | 300 a minute | |
| Checks, renders and audits of everyone | 30 minutes of work an hour, 2 hours a day | |

An address of IPv6 is its /64 network. Cloudflare counts the calls of an address in each of its locations, and not exactly.

When the work of the hour or the day is done, a check, a render or an audit is refused with the time to come back. The other tools go on.

The work of a call is held by its estimate before it starts and settled by the clock when it ends. A call that breaks down keeps what it held.

## What is logged

For each call: the tool, whether it was refused, its seconds and the bytes it made. No patch, no name, no address of a client. The logs of invocations, which Cloudflare would add, are off in `wrangler.toml`.

## Test

```bash
rustup target add wasm32-unknown-unknown
remote/build.sh
cargo test --release --manifest-path remote/Cargo.toml
node --test remote/tests/worker.test.mjs
cd remote && npx wrangler@4.177.0 dev      # http://localhost:8787/mcp, with stand-ins for the bucket and the budget
```

## Deploy

Needs the plan Workers Paid. In `remote/`:

1. In the dashboard, under Billing, set a spending limit for Workers, one for Durable Objects, and an alert. Each covers the whole account. R2 has none; what goes there is bounded by the budget.
2. Create the bucket, and the rule that empties it:

   ```bash
   npx wrangler@4.177.0 login
   npx wrangler@4.177.0 r2 bucket create autosynth-sounds
   npx wrangler@4.177.0 r2 bucket lifecycle add autosynth-sounds day --expire-days 1
   ```

3. Set an address in `wrangler.toml`: `routes = [{ pattern = "autosynth.example.com", custom_domain = true }]`, or `workers_dev = true`.
4. `npx wrangler@4.177.0 deploy`

Then look at the metrics of the Worker for a while. "Exceeded memory" there means that a patch the estimates miss, such as many long delays, came more than once in a row: a broken instance and a new one take 128 MB together until the first is collected.

To stop it: `npx wrangler@4.177.0 delete`.
