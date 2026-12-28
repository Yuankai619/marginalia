import assert from "node:assert/strict";
import test from "node:test";
import { load } from "./load-ts.mjs";

test("an expired session is announced without leaving the page, until a request succeeds again", async () => {
  const visited = [];
  globalThis.window = { location: { assign: (url) => visited.push(url) } };
  let status = 401;
  globalThis.fetch = async () => new Response("{}", { status });
  const { apiFetch, loginEnabled, onSessionChange, reportStatus, sessionExpired } = await load("session");
  let changes = 0;
  const stop = onSessionChange(() => changes++);
  assert.equal((await apiFetch("/api/x", { method: "PUT" })).status, 401);
  await apiFetch("/api/x");
  assert.deepEqual([sessionExpired(), changes], [true, 1]);
  status = 200;
  assert.equal(await loginEnabled(), false);
  assert.deepEqual([sessionExpired(), changes], [false, 2]);
  reportStatus(401); // XMLHttpRequest uploads report directly
  assert.equal(sessionExpired(), true);
  stop();
  reportStatus(200);
  assert.equal(changes, 3);
  assert.deepEqual(visited, []);
});

test("a failed logout shows the server's reason and stays on the page", async () => {
  const visited = [];
  globalThis.window = { location: { assign: (url) => visited.push(url) } };
  const { logout } = await load("session");
  globalThis.fetch = async () => Response.json({ detail: "請釋出磁碟空間" }, { status: 500 });
  await assert.rejects(logout(), /請釋出磁碟空間/);
  globalThis.fetch = async () => new Response("gateway", { status: 502 });
  await assert.rejects(logout(), /登出失敗/);
  assert.deepEqual(visited, []);
  globalThis.fetch = async () => new Response(null, { status: 204 });
  await logout();
  assert.deepEqual(visited, ["/login"]);
});
