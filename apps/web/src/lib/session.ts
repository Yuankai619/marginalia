// Deployments can put a login in front of the backend (docs/architecture.md, Login). Local development has none.
let leaving = false;

/** `fetch` for the local API: when the session has expired, reading data leads back to the login page. */
export async function apiFetch(path: string, init?: RequestInit) {
  const response = await fetch(path, init);
  // Failed writes keep the page, so a draft is not lost; the server's message says what to do.
  if (
    response.status === 401 &&
    !leaving &&
    (init?.method ?? "GET") === "GET"
  ) {
    leaving = true; // ask once: a page with an unsaved draft may refuse to leave
    const { pathname, search } = window.location;
    window.location.assign(
      `/login?next=${encodeURIComponent(pathname + search)}`,
    );
  }
  return response;
}

export async function loginEnabled(): Promise<boolean> {
  const response = await apiFetch("/api/health");
  return response.ok && (await response.json()).login === true;
}

export async function logout() {
  const response = await fetch("/logout", { method: "POST" });
  if (!response.ok) throw new Error("登出失敗，請再試一次");
  window.location.assign("/login");
}
