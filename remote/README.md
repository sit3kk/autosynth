# autosynth over HTTP

**This server has not been deployed.** A client such as Claude or ChatGPT can use the Worker's `/mcp` endpoint without signing in. The tools come from [the same library](../src/mcp.rs) as `uvx autosynth-audio mcp --out DIR`. Clients that support [MCP Apps](https://modelcontextprotocol.io/extensions/apps) also get a player.

A render gives an MP3 and a WAV. Anyone with the link can fetch the sound for up to 24 hours. Treat the URL and the file name as public. The bucket stays private. Patches can supply waves as numbers. There is no recordings folder, filesystem or network available to the Wasm module. Only the Worker can write the two outputs.

## What a month can cost

**There is no exact maximum invoice.** The default caps keep this server's R2 use inside Standard's free amounts even if cleanup stalls. Spam can still cost money before any code runs and on refused requests. Set both account limits before deploying.

USD checked on 2026-12-28. Assume a dedicated Workers Paid account, one Worker, one SQLite-backed Budget object and an initially empty Standard bucket. Calculations use 31 UTC days, decimal GB and the settings in [wrangler.toml](wrangler.toml). A billing window straddling UTC days can touch one more daily allowance. Cloudflare rounds billable usage up where specified.

### Enforced by the code

| What | Upper bound with these settings | Monthly price |
|---|---|---|
| Work charged for checks, audits and renders | min(24 × 1,800, 7,200) × 31 = 223,200 seconds, at most 223,200 admissions | If CPU equalled that charge, (223.2 − 30) million ms × $0.02 = $3.864. Actual CPU is metered separately. |
| [R2](https://developers.cloudflare.com/r2/pricing/) Class A | 700 files/day × 31 = 21,700 PUTs from at most 10,850 pairs | $0, then $4.50/million above 1 million |
| R2 payload written | 2 GB/day × 31 = 62 GB including attempted uploads | No per-byte write charge |
| R2 storage | 2 sets × 350 pairs × (12 MB WAV + 1 MB MP3) = 9.1 GB maximum live payload, even across months | $0 through 10 GB-month, then $0.015/GB-month today. New subscriptions from 2027-01-01 pay $0.0185, existing ones from 2027-03-15. |
| R2 Class B | 15,000/day × 31 = 465,000 GETs or HEADs including ranges | $0, then $0.36/million above 10 million. Egress and deletion are free. |
| [Durable Object](https://developers.cloudflare.com/durable-objects/platform/pricing/) calls for admitted work and downloads | (2 × 7,200 + 15,000) × 31 = 911,400 RPCs before refusals | $0 alone, then $0.15/million above 1 million |
| SQLite changes | (2 × 7,200 + 3 × 350 + 15,000) × 31 = 943,950 key writes/deletes at most | $0 through 50 million rows, then $1/million |
| SQLite data | One counter record with at most 1,800 / 30 = 60 simultaneous holds, plus 2 × 700 keys for slots and links | 5 GB-month included, then $0.20/GB-month. Physical database size is platform-managed. |
| Object duration | One object active continuously for 31 × 86,400 × 0.128 = 342,835.2 GB-s | $0 through 400,000 GB-s, then $12.50/million GB-s |
| Worker logs | Observability off, no application logs | $0 |

R2 averages daily storage peaks. A [one-day lifecycle](https://developers.cloudflare.com/r2/buckets/object-lifecycles/) typically deletes within another day and can take longer. The server alternates two sets of fixed keys on successive UTC days. Each slot can be reused only after the previous link expires. The object checks the random 128-bit link and the name before allowing a read. R2 metadata must match too, so a failed overwrite cannot serve another person's file. Keep the bucket private, without other writers. Raising the limits or replacing the object namespace changes these bounds.

### What only Cloudflare can stop

| Meter | Monthly calculation after included usage |
|---|---|
| [Workers Paid](https://developers.cloudflare.com/workers/platform/pricing/) | $5 subscription + $0.30 per million requests over 10 million + $0.02 per million CPU ms over 30 million |
| Additional Durable Object requests | Include refusals and unknown links in the RPC total above. Charge $0.15 per excess million. |
| SQLite reads | Up to two key lookups per RPC, including misses. First 25 billion rows included, then $0.001/million. |

At the work cap, if CPU matches the ledger and all other meters stay included, the estimate is **$5 + $3.864 ≈ $8.86**. Traffic outside the ledger can raise that figure without a fixed ceiling. With usage limits W and D dollars, plan for **$5 + W + D plus overshoot** and any excluded charges. The [Workers limit](https://developers.cloudflare.com/workers/platform/spend-management/) covers requests and CPU. The [Durable Objects limit](https://developers.cloudflare.com/durable-objects/platform/spend-management/) covers requests, duration and row operations. Neither stops stored-data charges. R2 has no spending limit.

Nothing here caps arrivals from many addresses. Even a 404, a rate refusal, a slow upload, protocol parsing, discovery and listing can consume Worker requests and CPU. A plausible random or expired sound name can cost a budget RPC and a read of the index, but no R2 operation. Refusals do not write state. Each warm instance remembers exhausted budgets until reset, briefly when reservations might still return capacity. Other instances, cold starts and simultaneous requests can still reach the object. A single object can become a bottleneck. Metering, enforcement delays and in-flight work can exceed either spending limit.

## How the limits work

- Start with 300 requests per minute per address, including **120 checks, audits or renders combined**. For example, 20 sessions sharing a Claude or ChatGPT outbound address could each make six tool calls per minute. At 30 only five such sessions would fit. This is a starting point for fairness. Cloudflare counts approximately and separately in each location, treating an IPv6 /64 as one address. We use only Cloudflare's connecting address and ignore client claims about identity. The whole-server caps still apply across all addresses and locations.
- A POST body gets 10 seconds, 64 KiB and at most 3,000 opening braces or brackets. Each MCP routing header gets 1 KiB. One call at a time in each instance can hold output buffers, with eight waiters for up to a minute. A lost turn can be replaced after 45 seconds. Disconnects can stop waiting, but cannot interrupt synchronous Wasm. A cut-off request can leave its full hold charged.
- Before patch compilation, the object reserves the entire 30-second invocation CPU allowance regardless of the estimate. Settlement measures elapsed wall time at the object, rounded up to seconds and clamped to 1–30. Waiting on the network can overcharge work. CPU before admission and after settlement is outside that measurement. The work ledger limits admissions, not billed processor time.
- A render also holds two files and 13 MB. Admission requires room for a full pair even for a short clip. After rendering, the server checks both sizes and settles once for the exact bytes **before** starting either PUT. A refusal with no files releases only its own file hold. A crash can keep the whole hold. Both uploads count even if one fails. A hold from a previous UTC hour cannot authorize an upload. A refusal gives a retry time. File caps leave checks and audits available, and exhaustion of work leaves discovery, listing and descriptions available. Missing or invalid settings fail closed.
- The [engine](src/lib.rs) accepts at most 8 estimated seconds of render work, 60 MB of estimated working buffers and 30 seconds of audio at 22.05, 24, 32, 44.1 or 48 kHz. Checks, renders and individual audit probes count both delay lines and the other long effect buffers. An audit can skip probes that do not fit. The estimate excludes some allocations.
- [build.sh](build.sh) sets a 76 MiB linker ceiling. A Wasm build without that flag fails. On first input [room.rs](src/room.rs) reserves 60 MiB for allocations above 64 KiB. Smaller lines such as those in a reverb compete for the remaining 16 MiB. We conservatively limit the extra effect buffers to 8 MiB in total, even if some go into the large pool. Review all three sizes and `LIMITS` together if changing one. Audio copies, concurrent requests and a trapped instance awaiting collection alongside its replacement can still exceed the Worker's 128 MB.

## Test locally

From the repository root, with the Wasm target installed, run the following commands.

```sh
remote/build.sh
cargo test --release --locked --manifest-path remote/Cargo.toml
node --test remote/tests/worker.test.mjs
node remote/tests/measure.mjs
node remote/tests/measure.mjs --audit
node --test --test-name-pattern='long delay' remote/tests/worker.test.mjs
cd remote && npx wrangler@4.177.0 dev --local
```

The measurement uses one Node process and one reused Wasm engine. It prints each preset's result, processor time, linear memory high-water mark and JS audio copies, then exercises custom waves with FM. The audit run measures each call with `process.cpuUsage()` against the 30 s invocation setting. Node peak RSS includes the runtime and garbage awaiting collection. Neither RSS nor Wasm linear memory measures total isolate usage. Local workerd does not enforce the production memory limit.

With the release bundle built using Rust 1.99.1 and Node 25.5.0, `node remote/tests/measure.mjs` rendered all 115 example phrases at 48 kHz without refusal. The largest working estimate was 52,995,732 bytes (`fold_drone`). Wasm peaked at 74,186,752 bytes. Peak RSS for the whole Node run was 214,512 KiB. The largest pair of JS copies was 9,327,282 bytes (`aurora`). The longest call used 4.126 s of CPU (`rising_skyline`). A 32-frame custom wavetable with FM rendered at two seconds. At 30 and 31 seconds the memory check refused it at 77 and 78 MB respectively, before rendering.

`node remote/tests/measure.mjs --audit` ran all 115 audits with no refusal. 114 passed. As in `autosynth audit trembling_voices`, that preset skipped the `every macro at 1` probe and returned an unknown result. The longest audit used 10.931 s of process CPU (`rising_skyline`) against the 30 s setting. Wasm peaked at 74,252,288 bytes and Node RSS at 145,040 KiB. Custom patches can take longer.

In an isolated run of `node --test --test-name-pattern='long delay' remote/tests/worker.test.mjs`, we sent ten requests each for 16 delays, three delays with 13 reverbs, and 16 reverbs. The first two exceeded 60 MB at 275 MB and 97 MB estimated. The last exceeded the smaller buffer allowance. All were refused before rendering. Wasm stayed at 65,273,856 bytes after the first request. Peak Node RSS was 109,216 KiB.

## Before the first deploy

1. Use a **separate Cloudflare account** on Workers Paid. Reaching the Workers limit stops every Worker in that account. In Billing → [Spend Management](https://developers.cloudflare.com/billing/manage/spend-management/), set a Workers usage limit, a separate Durable Objects limit and email alerts below them. Verify the recipients and active policies before deploying. An alert alone stops nothing.
2. In `remote/`, authenticate with Wrangler, then create the private Standard bucket and the rule for all keys. Verify the rule. Leave public bucket access off.

   ```sh
   npx wrangler@4.177.0 r2 bucket create autosynth-sounds
   npx wrangler@4.177.0 r2 bucket lifecycle add autosynth-sounds day --expire-days 1
   npx wrangler@4.177.0 r2 bucket lifecycle list autosynth-sounds
   ```

3. Set a custom domain at the top of `wrangler.toml`, for example `routes = [{ pattern = "autosynth.example.com", custom_domain = true }]`. Keep preview URLs and workers.dev off. Run `npx wrangler@4.177.0 deploy`.
4. Check the real domain before sharing `https://autosynth.example.com/mcp`. The same smoke test works locally with `http://localhost:8787`.

   ```sh
   host=https://autosynth.example.com
   curl -fsS "$host/mcp" -H 'Content-Type: application/json' \
     -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'
   curl -fsS "$host/mcp" -H 'Content-Type: application/json' \
     -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"render_patch","arguments":{"preset":"dry_sub","file":"sub.wav"}}}'
   ```

   Expect five tools, then two links and an expiry. Open the MP3 and run `curl -i --range 0-3 'WAV_URL'` with the returned WAV link. Expect 206 and `RIFF`. Check Worker CPU/errors, object requests and rows, and R2 operations and storage. Confirm links return 404 after expiry and lifecycle cleanup follows.

**To stop traffic immediately**, remove the custom domain and any other routes under Workers & Pages → autosynth → Settings → Domains & Routes. Disable workers.dev and preview URLs if enabled. Verify the public endpoint is unreachable. Leave lifecycle cleanup active and check the remaining stored data. Already running requests can finish.
