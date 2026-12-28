// One SQLite-backed Durable Object. Its synchronous KV operations have no
// yield between the check and the write. A returned grant waits for commit.
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
const MOST = 30; // cpu_ms in wrangler.toml, in seconds
export const WAV = 12_000_000;
export const MP3 = 1_000_000;
const PAIR = WAV + MP3;

// Wrangler supplies decimal strings. In particular, Number("") is not a limit.
export function limit(value, name) {
  if (typeof value !== "string" || !/^[1-9]\d*$/.test(value) || !Number.isSafeInteger(Number(value))) throw Error(name);
  return Number(value);
}

export function limits(env) {
  const read = (name) => limit(env[name], name);
  return {
    hour: read("HOUR_SECONDS"), day: read("DAY_SECONDS"),
    files: read("DAY_FILES"), bytes: read("DAY_BYTES"), reads: read("DAY_READS"),
  };
}

export class Budget {
  constructor(storage, { hour, day, files, bytes, reads }, now = Date.now) {
    if (![hour, day, files, bytes, reads].every((n) => Number.isSafeInteger(n) && n > 0)) {
      throw Error("missing or invalid budget");
    }
    Object.assign(this, { storage, hour, day, files, bytes, reads, now });
  }

  read() {
    const now = this.now();
    const hour = Math.floor(now / HOUR);
    const day = Math.floor(now / DAY);
    const s = this.storage.get("used") ?? {};
    if (s.hour > hour) throw Error("budget clock moved backwards");
    if (s.day !== day) Object.assign(s, { day, today: 0, files: 0, bytes: 0, pairs: 0, reads: 0 });
    // Old holds stay fully charged but can no longer authorize an upload.
    if (s.hour !== hour) Object.assign(s, { hour, lately: 0, held: {} });
    return s;
  }

  hold(render, admit) {
    const s = this.read();
    const tomorrow = (s.day + 1) * DAY;
    // A concurrent call can still return unused capacity.
    const full = (until, reason) => ({ until, reason, pending: Object.keys(s.held).length > 0 });
    if (s.today + MOST > this.day) return full(tomorrow, "daily server work");
    if (s.lately + MOST > this.hour) return full((s.hour + 1) * HOUR, "hourly server work");
    if (render) {
      if (s.files + 2 > this.files) return { ...full(tomorrow, "daily server file count"), files: true };
      if (s.bytes + PAIR > this.bytes) return { ...full(tomorrow, "daily server bytes"), files: true };
      s.files += 2;
      s.bytes += PAIR;
    }
    const refused = admit?.();
    if (refused) return refused;
    const id = crypto.randomUUID();
    s.today += MOST;
    s.lately += MOST;
    s.held[id] = { render, at: this.now() };
    this.storage.put("used", s);
    return { id, untilDay: tomorrow, expires: s.held[id].at + DAY };
  }

  // Settle exactly once, before either PUT. No refund after this, even if
  // only one file makes it. A lost settlement keeps the entire reservation.
  settle(id, bytes, name) {
    const s = this.read();
    const call = s.held[id];
    if (!call || !Number.isSafeInteger(bytes) || bytes < 0 || bytes > (call.render ? PAIR : 0)) return null;
    delete s.held[id];
    const took = Math.max(1, Math.min(MOST, Math.ceil((this.now() - call.at) / 1000)));
    s.today -= MOST - took;
    s.lately -= MOST - took;
    let slot;
    if (call.render) {
      s.bytes -= PAIR - bytes;
      if (!bytes) s.files -= 2;
      else {
        // Alternate two sets of keys. Even a failed lifecycle rule cannot
        // grow the bucket forever. Replace the old link with the new one.
        slot = (s.day % 2) + "-" + s.pairs++;
        const old = this.storage.get(slot);
        if (old) this.storage.delete(old);
        this.storage.put(slot, name);
        this.storage.put(name, { slot, expires: call.at + DAY });
      }
    }
    this.storage.put("used", s);
    return { took, slot };
  }

  download(name) {
    const s = this.read();
    if (s.reads >= this.reads) return { until: (s.day + 1) * DAY };
    const link = this.storage.get(name);
    if (!link || link.expires <= this.now()) return null;
    s.reads++;
    this.storage.put("used", s);
    return link;
  }
}
