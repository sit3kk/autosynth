import { limit } from "./budget.js";

const DAY = 86_400_000;
const WINDOW = 600_000;
const tomorrow = (now) => (Math.floor(now / DAY) + 1) * DAY;

// Same object as the work ledger. Never yield between a check and its writes.
// The provider sees only this request's writes until commit checks the records
// it read. In particular two exchanges cannot both consume the same code.
export class Access {
  constructor(storage, env) {
    this.storage = storage;
    const read = (name) => limit(env[name], name);
    this.short = read("CALLS_TEN_MINUTES");
    this.daily = read("CALLS_DAY");
    this.address = read("GRANTS_ADDRESS_DAY");
    this.grants = read("GRANTS_DAY");
    this.starts = read("CONSENTS_DAY");
    this.tokens = read("TOKENS_ID_DAY");
    this.sql = storage.sql;
    this.sql.exec("CREATE TABLE IF NOT EXISTS access (name TEXT PRIMARY KEY, value TEXT NOT NULL, expires INTEGER NOT NULL)");
    this.sql.exec("CREATE INDEX IF NOT EXISTS expiry ON access(expires)");
  }

  get(name) {
    return this.sql.exec("SELECT value FROM access WHERE name=? AND expires>?", name, Date.now()).toArray()[0]?.value ?? null;
  }

  list(prefix) {
    // The only list the provider needs is the live tokens of one grant.
    if (!prefix.startsWith("token:")) throw Error("unexpected list");
    return this.sql.exec("SELECT name FROM access WHERE name>=? AND name<? AND expires>?",
      prefix, prefix + "\uffff", Date.now()).toArray();
  }

  put(name, value, expires) {
    // A missed hourly sweep cannot accumulate a backlog. Every new row
    // also makes room by deleting one expired row, if there is one.
    this.sql.exec("DELETE FROM access WHERE name=(SELECT name FROM access WHERE expires<=? ORDER BY expires LIMIT 1)", Date.now());
    this.sql.exec("INSERT INTO access VALUES(?,?,?) ON CONFLICT(name) DO UPDATE SET value=excluded.value, expires=excluded.expires",
      name, value, expires);
  }

  expire() {
    this.sql.exec("DELETE FROM access WHERE expires<=?", Date.now());
  }

  // Count admissions, including failed renders. Never clear a rolling window at midnight.
  admit(id) {
    if (!id) throw Error("missing connection");
    const now = Date.now();
    const end = tomorrow(now);
    const key = "calls:" + id;
    const old = JSON.parse(this.get(key));
    const recent = old?.recent.filter((t) => t > now - WINDOW) ?? [];
    const count = old?.end === end ? old.count : 0;
    if (count >= this.daily) {
      const until = recent.length >= this.short ? Math.max(end, recent[0] + WINDOW) : end;
      return { personal: "daily calls", until };
    }
    if (recent.length >= this.short) return { personal: "calls in ten minutes", until: recent[0] + WINDOW };
    recent.push(now);
    this.put(key, JSON.stringify({ end, count: count + 1, recent }), Math.max(end, now + WINDOW));
  }

  commit({ reads, writes, action, network }) {
    return this.storage.transactionSync(() => {
      for (const [name, value] of reads) {
        if (this.get(name) !== value) return { conflict: true };
      }
      const until = tomorrow(Date.now());
      const counters = [];
      if (action === "start") counters.push(["starts", this.starts, "daily connection pages"]);
      if (action === "connect") {
        // Do not count yesterday's network tag against today's allowance.
        if (network.day !== Math.floor(Date.now() / DAY)) return { conflict: true };
        counters.push(["grants", this.grants, "daily connections on this server"],
          ["network:" + network.tag, this.address, "daily connections from this network"]);
      }
      for (const [name, value] of writes) {
        if (value && name.startsWith("token:")) {
          counters.push(["issued:" + JSON.parse(value).userId, this.tokens, "daily tokens for this connection"]);
        }
      }
      const next = [];
      for (const [name, max, reason] of counters) {
        const used = Number(this.get(name));
        if (used >= max) return { reason, until };
        next.push([name, String(used + 1), until]);
      }
      for (const [name, value, expires] of [...next, ...writes]) {
        if (value === null) this.sql.exec("DELETE FROM access WHERE name=?", name);
        else this.put(name, value, expires);
      }
      return {};
    });
  }
}

// The subset of the provider's KV interface used by our pinned configuration.
// No client registrations, persistent metadata cache or permanent records.
export class Session {
  constructor(object, fixedClient) {
    this.fixedClient = fixedClient;
    this.object = object;
    this.reads = new Map();
    this.writes = new Map();
  }

  async get(name, options) {
    if (this.fixedClient && name === "client:" + this.fixedClient.clientId) return this.fixedClient;
    if (!this.reads.has(name)) this.reads.set(name, await this.object.lookup(name));
    const value = this.writes.has(name) ? this.writes.get(name)[0] : this.reads.get(name);
    return options?.type === "json" ? JSON.parse(value) : value;
  }

  async put(name, value, options) {
    const expires = options?.expiration * 1000 || Date.now() + options?.expirationTtl * 1000;
    if (!Number.isSafeInteger(expires) || expires <= Date.now() || value.length > 16384) throw Error("invalid OAuth record");
    this.writes.set(name, [value, expires]);
  }

  async delete(name) {
    this.writes.set(name, [null]);
  }

  async list({ prefix }) {
    return { keys: await this.object.tokens(prefix), list_complete: true };
  }

  commit(action, network) {
    const writes = Array.from(this.writes, ([name, entry]) => [name, ...entry]);
    return this.object.commit({ reads: [...this.reads], writes, action, network });
  }
}
