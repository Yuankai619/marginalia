import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

test("an expired session leaves once on reads and never on writes", async () => {
  const visited = [];
  globalThis.window = {
    location: { pathname: "/c/demo", search: "?a=1", assign: (url) => visited.push(url) },
  };
  let status = 401;
  globalThis.fetch = async () => new Response("{}", { status });
  const { apiFetch, loginEnabled } = await load("session");
  assert.equal((await apiFetch("/api/x", { method: "PUT" })).status, 401);
  assert.deepEqual(visited, []);
  await apiFetch("/api/x");
  await apiFetch("/api/x");
  assert.deepEqual(visited, ["/login?next=%2Fc%2Fdemo%3Fa%3D1"]);
  status = 200;
  assert.equal(await loginEnabled(), false);
});
