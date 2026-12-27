// Deployments can put a login in front of the backend (docs/architecture.md, Login). Local development has none.
let expired = false;
const listeners = new Set<() => void>();

export const sessionExpired = () => expired;

export function onSessionChange(listener: () => void) {
  listeners.add(listener);
  return () => {
    listeners.delete(listener);
  };
}

/**
 * Every request to the backend reports its status here, however it was sent. An expired session shows a notice
 * (SessionNotice) and nothing else: leaving the page could lose a draft or cut off a recording.
 */
export function reportStatus(status: number) {
  if (expired === (status === 401)) return;
  expired = !expired;
  for (const listener of listeners) listener();
}

/** `fetch` for the local API. */
export async function apiFetch(path: string, init?: RequestInit) {
  const response = await fetch(path, init);
  reportStatus(response.status);
  return response;
}

export async function loginEnabled(): Promise<boolean> {
  const response = await apiFetch("/api/health");
  return response.ok && (await response.json()).login === true;
}

export async function logout() {
  const response = await fetch("/logout", { method: "POST" });
  if (!response.ok) {
    const detail = (await response.json().catch(() => null))?.detail;
    throw new Error(detail || "登出失敗，請再試一次");
  }
  window.location.assign("/login");
}
