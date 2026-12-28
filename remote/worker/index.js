import { DurableObject } from "cloudflare:workers";
import module from "../dist/autosynth.wasm";
import { Budget as Ledger, limits } from "./budget.js";
import { engine } from "./engine.js";
import { ledger } from "./server.js";
import { Access } from "./access.js";
import { connect } from "./oauth.js";

const one = engine(module);

export default {
  fetch: (request, env, ctx) => connect(request, env, ctx, one),
  scheduled: (_, env) => ledger(env).expire(),
};

export class Budget extends DurableObject {
  constructor(state, env) {
    super(state, env);
    this.access = new Access(state.storage, env);
    this.ledger = new Ledger(state.storage.kv, limits(env));
  }

  hold(render, person) {
    return this.ledger.hold(render, () => this.access.admit(person));
  }

  lookup(name) {
    return this.access.get(name);
  }

  tokens(prefix) {
    return this.access.list(prefix);
  }

  commit(batch) {
    return this.access.commit(batch);
  }

  expire() {
    this.access.expire();
  }

  download(name) {
    return this.ledger.download(name);
  }

  settle(id, bytes, name) {
    return this.ledger.settle(id, bytes, name);
  }
}
