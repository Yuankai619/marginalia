// There is no backend and no login here. Replaces apps/web/src/lib/session.ts.
const gone = async (): Promise<never> => {
  throw new Error("The demo has no backend");
};
export const apiFetch: (path: string, init?: RequestInit) => Promise<Response> =
  gone;
export const logout = gone;
export const loginEnabled = async () => false;
export const sessionExpired = () => false;
export const onSessionChange = (_listener: () => void) => () => {};
export const reportStatus = (_status: number) => {};
