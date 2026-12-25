import { DurableObject } from "cloudflare:workers";
import module from "../dist/autosynth.wasm";
import { Budget as Ledger } from "./budget.js";
import { engine } from "./engine.js";
import { handle } from "./server.js";

const one = engine(module);

export default { fetch: (request, env, ctx) => handle(request, env, ctx, one) };

export class Budget extends DurableObject {
  constructor(state, env) {
    super(state, env);
    const limits = { hour: Number(env.HOUR_SECONDS), day: Number(env.DAY_SECONDS) };
    this.ledger = new Ledger(state.storage, limits);
  }

  hold(work) {
    return this.ledger.hold(work);
  }

  settle(id) {
    return this.ledger.settle(id);
  }
}
