import { DurableObject } from "cloudflare:workers";
import module from "../dist/autosynth.wasm";
import { Budget as Ledger, limits } from "./budget.js";
import { engine } from "./engine.js";
import { handle } from "./server.js";

const one = engine(module);

export default { fetch: (request, env, ctx) => handle(request, env, ctx, one) };

export class Budget extends DurableObject {
  constructor(state, env) {
    super(state, env);
    this.ledger = new Ledger(state.storage.kv, limits(env));
  }

  hold(render) {
    return this.ledger.hold(render);
  }

  download(name) {
    return this.ledger.download(name);
  }

  settle(id, bytes, name) {
    return this.ledger.settle(id, bytes, name);
  }
}
