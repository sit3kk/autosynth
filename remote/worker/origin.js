// Use this entry point only behind the public proxy. Without its secret,
// even a request directly to the workers.dev address must fail closed.
import worker from "./index.js";
import { viaProxy } from "./proxy.js";

export { Budget } from "./index.js";
export default {
  fetch: (request, env, ctx) => viaProxy(request, env, ctx, worker.fetch),
  scheduled: worker.scheduled,
};
