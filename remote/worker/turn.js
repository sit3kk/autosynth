// Lets one call at a time work and hold its files. A request must not wait for
// a promise of another, so it looks again and again.
const LOOK = 250;
const PATIENCE = 60_000;
/// Longer than a call takes: a turn that old is of a request that was cut off.
/// It is less than the patience, so that one lost turn refuses nobody.
const STALE = 45_000;

export function turns(now = Date.now, sleep = (ms) => new Promise((done) => setTimeout(done, ms))) {
  let mine;
  let waiting = 0;

  return {
    /// Gives what ends the turn, or nothing when it took too long to come.
    async take(signal) {
      if (waiting >= 8) return;
      const from = now();
      while (mine && now() - mine.from < STALE) {
        if (signal?.aborted || now() - from > PATIENCE) return;
        waiting++;
        try { await sleep(LOOK); } finally { waiting--; }
      }
      const turn = { from: now() };
      mine = turn;
      const end = () => {
        if (mine === turn) mine = undefined;
      };
      end.current = () => mine === turn;
      return end;
    },
  };
}
