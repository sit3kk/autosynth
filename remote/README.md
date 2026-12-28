# autosynth over HTTP

The public connector uses `https://autosynth.autodeck.studio/mcp`. A client such as Claude or ChatGPT can use the Worker's `/mcp` endpoint by pressing **Connect**. There is no autosynth account, password or email address. The tools come from [the same library](../src/mcp.rs) as `uvx autosynth-audio mcp --out DIR`. Clients that support [MCP Apps](https://modelcontextprotocol.io/extensions/apps) also get a player.

A render gives an MP3 and a WAV. Anyone with the link can fetch the sound for up to 24 hours. Treat the URL and the file name as public. The bucket stays private. Patches can supply waves as numbers. There is no recordings folder, filesystem or network available to the Wasm module. Only the Worker can write the two outputs.

## Connect

Add `https://<your-domain>/mcp` as a remote OAuth connector in [Claude](https://support.claude.com/en/articles/11175166-get-started-with-custom-connectors-using-remote-mcp) or [ChatGPT](https://developers.openai.com/plugins/build/auth). Choose the client metadata document (CIMD). Dynamic registration is disabled. [Workers OAuth Provider](https://github.com/cloudflare/workers-oauth-provider) handles S256 PKCE, issuer identification, the consent cookie, codes and tokens. The only scope is `synth`. Only these client and callback pairs are accepted.

| Client ID | Exact callback |
|---|---|
| [Claude](https://claude.ai/oauth/mcp-oauth-client-metadata) | `https://claude.ai/api/mcp/auth_callback` |
| [ChatGPT](https://chatgpt.com/oauth/client.json) | `https://chatgpt.com/connector_platform_oauth_redirect` |
| `autosynth-chatgpt` (predefined public client, no secret) | `https://chatgpt.com/connector_platform_oauth_redirect` |

Both documents validated from Node and reached the consent page through the public proxy. Local workerd received HTTP 403 fetching ChatGPT's document. A rejected document stops that flow. If the builder supports a predefined public client, select it explicitly with the ID above. Check that the callback shown by ChatGPT agrees exactly. The stable URI relies on RFC 9207 `iss`. No wildcard or per-app callback is accepted. A successful consent test with local Turnstile keys does not verify the full connection in either app.

The consent screen gives the destination and permission in plain text. Close the page to decline. The form requires the same origin, the provider's browser-bound one-use handle and [server-verified Turnstile](https://developers.cloudflare.com/turnstile/get-started/server-side-validation/). Cloudflare processes the browser challenge. We keep a keyed, daily digest of the connecting browser's address (IPv6 /64) in a separate counter until midnight. No raw address, name, email or digest is attached to a grant. A random ID identifies a **connection**. Refresh keeps it. Reconnecting can create another ID, so a person with multiple connections or networks can get several allowances. Request fields and headers such as `openai/subject` never identify a person.

Consent and code records each last ten minutes. Access lasts one hour at most. Refresh tokens rotate and the grant ends seven days after code exchange, even when active. The provider accepts the previous refresh token until its replacement is used. POST a form with `client_id` and `token` to the advertised revocation endpoint (`/oauth/token`). Revoking a refresh token removes the grant and its access tokens. Disconnecting does not invalidate already shared sound links.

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
| Work and download ledger changes | (2 × 7,200 + 3 × 350 + 15,000) × 31 = 943,950 key writes/deletes at most | $0 through 50 million rows, then $1/million |
| Work and download ledger data | One counter record with at most 1,800 / 30 = 60 simultaneous holds, plus 2 × 700 keys for slots and links | 5 GB-month included, then $0.20/GB-month. Physical database size is platform-managed. |
| Object duration | One object active continuously for 31 × 86,400 × 0.128 = 342,835.2 GB-s | $0 through 400,000 GB-s, then $12.50/million GB-s |
| Worker logs | Observability off. The provider may emit diagnostics on failed metadata fetches. Keep log collection and export off. | $0 |
| [Turnstile Free](https://developers.cloudflare.com/turnstile/plans/) | Unlimited challenges. Siteverify calls still use Worker time. | $0 |
| New pages and grants | 2,000 × 31 = 62,000 consent transactions. 3 × 31 = 93 grants per address within 100 × 31 = 3,100 server-wide. | Included below |
| Token issues including refresh | A day can touch 9 grant cohorts (10 min to exchange, then 7 days). 9 × 100 × 32 × 31 = 892,800 token issues. | Included below |
| Extra SQLite upserts | Per day, 2 × 2,000 for pages, 3 × 100 for grants, 3 × 28,800 for token issues and up to 7,200 call counters. 97,900 × 31 = 3,034,900. | No Workers KV operations |
| Extra SQLite changes including deletes | At most one removal per upsert plus 77,902 carried rows. Allow a table and two [index writes](https://developers.cloudflare.com/d1/platform/pricing/) per change. 3 × (2 × 3,034,900 + 77,902) = 18,443,106 row writes. | With the ledger, below 50 million included |
| Extra stored data | 77,902 rows × 16 KiB = 1.28 GB of values at most. Keys, indexes and SQLite overhead are separate. | Shares the 5 GB-month allowance |
| Successful work, OAuth changes, downloads and scheduled cleanup | 911,400 ledger RPCs + 223,200 access lookups for admitted work + 62,000 pages + 2 × 3,100 approvals + 2 × 892,800 issues + 4 × (892,800 + 57,600 + 3,100 + 900) possible token or grant removals + 744 hourly sweeps = 6,806,744 RPCs | At most $0.90 for these RPCs after rounding up six excess millions |

The provider's KV interface is backed by the same SQLite Durable Object. A code exchange, grant or refresh commits its whole batch only if the rows read are still current. Revocation lists only one grant's tokens. There is no eventually consistent copy of a token. Expired records disappear from reads immediately. An hourly trigger deletes them. Each upsert also removes one expired row if available, so even a stalled trigger cannot grow the table without bound. The live row bound includes two days of pages (4,000), grants (900 over nine cohorts), two days of access tokens (57,600), address counters (100), issuance counters (900), two days of call counters (14,400) and two global counters. This assumes unchanged defaults and one database. Monitor physical size and cleanup failures.

R2 averages daily storage peaks. A [one-day lifecycle](https://developers.cloudflare.com/r2/buckets/object-lifecycles/) typically deletes within another day and can take longer. The server alternates two sets of fixed keys on successive UTC days. Each slot can be reused only after the previous link expires. The object checks the random 128-bit link and the name before allowing a read. R2 metadata must match too, so a failed overwrite cannot serve another person's file. Keep the bucket private, without other writers. Raising the limits or replacing the object namespace changes these bounds.

### What only Cloudflare can stop

| Meter | Monthly calculation after included usage |
|---|---|
| [Workers Paid](https://developers.cloudflare.com/workers/platform/pricing/) | $5 subscription + $0.30 per million requests over 10 million + $0.02 per million CPU ms over 30 million |
| Additional Durable Object requests | Include refusals and unknown links in the RPC total above. Charge $0.15 per excess million. |
| SQLite reads | Count lookup misses, commit checks, live tokens listed on revocation, expired-row searches and cleanup. First 25 billion rows included, then $0.001/million. |

At the work cap, if CPU matches the ledger, the bounded RPCs reach their ceiling and all other meters stay included, the estimate is **$5 + $3.864 + $0.90 ≈ $9.76**. Traffic outside the ledger can raise that figure without a fixed ceiling. With usage limits W and D dollars, plan for **$5 + W + D plus overshoot** and any excluded charges. The [Workers limit](https://developers.cloudflare.com/workers/platform/spend-management/) covers requests and CPU. The [Durable Objects limit](https://developers.cloudflare.com/durable-objects/platform/spend-management/) covers requests, duration and row operations. Neither stops stored-data charges. R2 has no spending limit.

The public endpoints have additional costs without an exact ceiling.

- `/`, unknown paths, metadata discovery, the `/mcp` challenge and `/s/` all use Worker requests and CPU. Valid-looking audio links can also cost an object lookup.
- `GET /authorize` can fetch an allowlisted document before the page cap. A POST can look up consent, call Siteverify and fetch metadata before a grant refusal. A spammer can exhaust page or grant capacity for the day.
- `POST /oauth/token` supports exchange, refresh and revocation. Failed requests can still fetch client metadata and read the object. Public client documents can use Cloudflare's Cache API. Their persistent KV fallback is off.
- A plausible bearer credential can cost a token lookup even before an address refusal. Authenticated listing, descriptions, invalid calls, quota refusals, racing commits, retries and requests outside the admitted work count add requests, object calls and reads. The table counts only successful changes, admitted work, allowed downloads and routine cleanup. Additional RPCs can take the total above $0.90.

Nothing here caps arrivals from many addresses. Even a 404, a rate refusal, a slow upload, protocol parsing, discovery and listing can consume Worker requests and CPU. A plausible random or expired sound name can cost a budget RPC and a read of the index, but no R2 operation. Work and file budget refusals do not write state. Each warm instance remembers exhausted budgets until reset, briefly when reservations might still return capacity. Other instances, cold starts and simultaneous requests can still reach the object. A single object can become a bottleneck. Metering, enforcement delays and in-flight work can exceed either spending limit.

## How the limits work

- All `/mcp` requests require a bearer token. Check its audience, scope and lifetime before reading the patch or calling Wasm. Authenticated MCP requests bypass the per-address rate limiter. The object counts a combined 20 checks, audits or renders per connection in a rolling ten minutes and 100 per UTC day. Every admitted attempt counts, including failed renders. The rolling window crosses midnight. Refusals identify the limit and retry time.
- Public requests, including OAuth and downloads, share an approximate 300 per minute per address per Cloudflare location. Grant creation also has exact daily caps per browser network and server. Configure all limits in [wrangler.toml](wrangler.toml). Only the shared budgets protect the bill.
- A POST body gets 10 seconds, 64 KiB and at most 3,000 opening braces or brackets. Each MCP routing header gets 1 KiB. One call at a time in each instance can hold output buffers, with eight waiters for up to a minute. A lost turn can be replaced after 45 seconds. Disconnects can stop waiting, but cannot interrupt synchronous Wasm. A cut-off request can leave its full hold charged.
- Before patch compilation, the object reserves the entire 30-second invocation CPU allowance regardless of the estimate. Settlement measures elapsed wall time at the object, rounded up to seconds and clamped to 1–30. Waiting on the network can overcharge work. CPU before admission and after settlement is outside that measurement. The work ledger limits admissions, not billed processor time.
- A render also holds two files and 13 MB. Admission requires room for a full pair even for a short clip. After rendering, the server checks both sizes and settles once for the exact bytes **before** starting either PUT. A refusal with no files releases only its own file hold. A crash can keep the whole hold. Both uploads count even if one fails. A hold from a previous UTC hour cannot authorize an upload. A refusal gives a retry time. File caps leave checks and audits available, and exhaustion of work leaves discovery, listing and descriptions available. Missing or invalid settings fail closed.
- The [engine](src/lib.rs) accepts at most 8 estimated seconds of render work, 60 MB of estimated working buffers and 30 seconds of audio at 22.05, 24, 32, 44.1 or 48 kHz. Checks, renders and individual audit probes count both delay lines and the other long effect buffers. An audit can skip probes that do not fit. The estimate excludes some allocations.
- [build.sh](build.sh) sets a 76 MiB linker ceiling. A Wasm build without that flag fails. On first input [room.rs](src/room.rs) reserves 60 MiB for allocations above 64 KiB. Smaller lines such as those in a reverb compete for the remaining 16 MiB. We conservatively limit the extra effect buffers to 8 MiB in total, even if some go into the large pool. Review all three sizes and `LIMITS` together if changing one. Audio copies, concurrent requests and a trapped instance awaiting collection alongside its replacement can still exceed the Worker's 128 MB.

## Test locally

From the repository root, with the Wasm target installed, run the following commands.

```sh
npm ci --prefix remote --ignore-scripts
remote/build.sh
cargo test --release --locked --manifest-path remote/Cargo.toml
node --test remote/tests/*.test.mjs
node remote/tests/measure.mjs
node remote/tests/measure.mjs --audit
node --test --test-name-pattern='long delay' remote/tests/worker.test.mjs
cd remote && npx wrangler@4.177.0 dev --local --ip 127.0.0.1 --port 8787 \
  --var TURNSTILE_SITEKEY:1x00000000000000000000AA \
  --var TURNSTILE_SECRET:1x0000000000000000000000000000000AA
```

With Node 25, in another shell from the root, run `node remote/tests/connect.mjs` for Claude's document, add `8787 --chatgpt` for ChatGPT's document or `8787 --predefined` for its fixed ID. The script follows the protocol without opening either real connector or following the callback. It sends Cloudflare's [test token](https://developers.cloudflare.com/turnstile/troubleshooting/testing/) to the Worker. Only loopback accepts the test verification. To exercise rejection use the failing secret `2x0000000000000000000000000000000AA` and `8787 --predefined --deny`. Use a fresh local state directory if the daily grant limit is spent. The real widget, hostname and action need a production check.

The measurement uses one Node process and one reused Wasm engine. It prints each preset's result, processor time, linear memory high-water mark and JS audio copies, then exercises custom waves with FM. The audit run measures each call with `process.cpuUsage()` against the 30 s invocation setting. Node peak RSS includes the runtime and garbage awaiting collection. Neither RSS nor Wasm linear memory measures total isolate usage. Local workerd does not enforce the production memory limit.

With the release bundle built using Rust 1.99.1 and Node 25.5.0, `node remote/tests/measure.mjs` rendered all 115 example phrases at 48 kHz without refusal. The largest working estimate was 52,995,732 bytes (`fold_drone`). Wasm peaked at 74,186,752 bytes. Peak RSS for the whole Node run was 214,512 KiB. The largest pair of JS copies was 9,327,282 bytes (`aurora`). The longest call used 4.126 s of CPU (`rising_skyline`). A 32-frame custom wavetable with FM rendered at two seconds. At 30 and 31 seconds the memory check refused it at 77 and 78 MB respectively, before rendering.

`node remote/tests/measure.mjs --audit` ran all 115 audits with no refusal. 114 passed. As in `autosynth audit trembling_voices`, that preset skipped the `every macro at 1` probe and returned an unknown result. The longest audit used 10.931 s of process CPU (`rising_skyline`) against the 30 s setting. Wasm peaked at 74,252,288 bytes and Node RSS at 145,040 KiB. Custom patches can take longer.

In an isolated run of `node --test --test-name-pattern='long delay' remote/tests/worker.test.mjs`, we sent ten requests each for 16 delays, three delays with 13 reverbs, and 16 reverbs. The first two exceeded 60 MB at 275 MB and 97 MB estimated. The last exceeded the smaller buffer allowance. All were refused before rendering. Wasm stayed at 65,273,856 bytes after the first request. Peak Node RSS was 109,216 KiB.

## Two accounts for the public connector

The domain belongs to the Autodeck account. [The proxy](proxy.toml) there forwards requests to a fixed HTTPS Worker on the Autosynth account. Only the proxy has the custom domain. The origin uses [worker/origin.js](worker/origin.js) instead of the standalone entry point. It refuses direct requests without the matching secret, before OAuth, storage or synthesis. The public domain is the only OAuth issuer. Turnstile must allow that hostname.

[Cross-zone requests](https://developers.cloudflare.com/fundamentals/reference/http-headers/#cf-connecting-ip) replace the browser address. The proxy overwrites both private headers, supplies the address it received from Cloudflare and never follows redirects. The origin restores the public URL and browser address after checking the secret. The address controls abuse limits only. OAuth identifies the connection.

| Additional cost outside the Autosynth account | Bound |
|---|---|
| Autodeck proxy on [Workers Free](https://developers.cloudflare.com/workers/platform/limits/) | One invocation per incoming request, at most one upstream fetch and no storage. The account shares 100,000 requests per UTC day (3.1 million in 31 days) and has 10 ms CPU per HTTP request. Spam can interrupt other Workers on that account. |
| Direct requests to the Autosynth workers.dev hostname | Each invokes the paid Worker even when refused. The request and CPU spending limit applies with the same delay as other refusals. |

For a two-account deployment, keep separate Wrangler profiles. Start with a copy of `wrangler.toml` in this directory. Set `main` to `worker/origin.js`, enable `workers_dev`, keep previews off and copy `ISSUER` and `UPSTREAM` from the proxy vars. Set the public sitekey. Generate one random 32-byte `PROXY_SECRET` and provide the same value to both Workers as an encrypted secret. Supply `TURNSTILE_SECRET` only to the origin. Use Wrangler's `deploy --secrets-file` with private JSON files outside the repository. Never log the values. Deploy the origin first, then the domain Worker with `--config proxy.toml`. Verify direct access to the origin returns 404, while the public MCP endpoint returns 401 with the public issuer in discovery. For shutdown detach the public custom domain, disable the origin workers.dev URL and stop its cron. Never deploy the standalone entry point on the origin behind the proxy.

## Before the first standalone deploy

1. Use a **separate Cloudflare account** on Workers Paid. Reaching the Workers limit stops every Worker in that account. In Billing → [Spend Management](https://developers.cloudflare.com/billing/manage/spend-management/), set a Workers usage limit, a separate Durable Objects limit and email alerts below them. Verify the recipients and active policies before deploying. An alert alone stops nothing.
2. In `remote/`, authenticate with Wrangler, then create the private Standard bucket and the rule for all keys. Verify the rule. Leave public bucket access off.

   ```sh
   npx wrangler@4.177.0 r2 bucket create autosynth-sounds
   npx wrangler@4.177.0 r2 bucket lifecycle add autosynth-sounds day --expire-days 1
   npx wrangler@4.177.0 r2 bucket lifecycle list autosynth-sounds
   ```

3. Choose a custom domain at the top of `wrangler.toml`, for example `routes = [{ pattern = "autosynth.example.com", custom_domain = true }]`. Set `ISSUER` to the matching HTTPS origin without a trailing slash. Keep previews and workers.dev off. Create a Turnstile widget for that exact hostname, set `TURNSTILE_SITEKEY` and supply `TURNSTILE_SECRET` with Wrangler secret management. Never use test keys in production. Run `npm ci --ignore-scripts` in `remote/` and use `npx wrangler@4.177.0 deploy` only after the spending controls and production credentials are ready.
4. Check `curl -i https://autosynth.example.com/mcp` returns 401 with a resource metadata URL. Check both discovery documents, S256 and the issuer. Connect separately from Claude and ChatGPT, verify the displayed destination and complete Turnstile. Expect five tools. Render `dry_sub`, open the MP3 and use `curl -i --range 0-3 'WAV_URL'` without a token to check for 206 and `RIFF`. Verify refresh and revocation, the hourly sweep, Worker CPU/errors, object requests and rows, R2 operations, link expiry and lifecycle cleanup before sharing the URL.

**To stop traffic immediately**, remove the custom domain and any other routes under Workers & Pages → autosynth → Settings → Domains & Routes. Disable workers.dev and preview URLs if enabled. Verify the public endpoint is unreachable. Leave lifecycle cleanup active and check the remaining stored data. Already running requests can finish.
