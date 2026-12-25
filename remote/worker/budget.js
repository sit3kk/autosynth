// How many seconds of work the whole server does in an hour and in a day. The
// work is held before a call by its estimate and settled after it by the clock,
// which moves in a Worker only between requests: so it is read here.
const HOUR = 3_600_000;
const DAY = 24 * HOUR;
/// WebAssembly takes longer than the machine the estimates are from.
const SLOWER = 2;
/// The most a call can take: `cpu_ms` in wrangler.toml, in seconds.
const MOST = 30;
/// What no estimate has: reading the patch, measuring, the files.
const LEAST = 1;

export class Budget {
  constructor(storage, { hour, day }, now = Date.now) {
    if (!(hour > 0 && day > 0)) throw new Error("the budget needs HOUR_SECONDS and DAY_SECONDS");
    Object.assign(this, { storage, hour, day, now });
  }

  async read() {
    const now = this.now();
    const hour = Math.floor(now / HOUR);
    const day = Math.floor(now / DAY);
    const s = (await this.storage.get("used")) ?? {};
    if (s.day !== day) Object.assign(s, { day, today: 0 });
    // What an ended hour still holds stays counted in the day.
    if (s.hour !== hour) Object.assign(s, { hour, lately: 0, held: {} });
    return s;
  }

  /// `{id}`, or `{until}` when there is no work left before that time.
  async hold(work) {
    const s = await this.read();
    const held = Math.min(LEAST + work * SLOWER, MOST);
    if (s.today + held > this.day) return { until: (s.day + 1) * DAY };
    if (s.lately + held > this.hour) return { until: (s.hour + 1) * HOUR };
    const id = crypto.randomUUID();
    s.today += held;
    s.lately += held;
    s.held[id] = { held, at: this.now() };
    await this.storage.put("used", s);
    return { id };
  }

  /// Gives the seconds the call took.
  async settle(id) {
    const s = await this.read();
    const call = s.held[id];
    if (!call) return null;
    delete s.held[id];
    const took = Math.min((this.now() - call.at) / 1000, MOST);
    s.today = Math.max(0, s.today + took - call.held);
    s.lately = Math.max(0, s.lately + took - call.held);
    await this.storage.put("used", s);
    return took;
  }
}
