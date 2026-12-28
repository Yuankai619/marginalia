// The demo keeps its address in memory. Only what the web app uses of react-router-dom is here.
import {
  type AnchorHTMLAttributes,
  createContext,
  type Ref,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";

let current = "/";
const listeners = new Set<() => void>();
type Block = { active: () => boolean; hold: (go: () => void) => void };
const blocks = new Set<Block>();

const subscribe = (notify: () => void) => {
  listeners.add(notify);
  return () => listeners.delete(notify);
};
export const address = () => current;

/** Goes to a page without asking: the demo itself moving on. */
export function jump(to: string) {
  current = to;
  for (const notify of [...listeners]) notify();
}
function go(to: string) {
  const block = [...blocks].find((item) => item.active());
  if (block) block.hold(() => jump(to));
  else jump(to);
}
export const useAddress = () => useSyncExternalStore(subscribe, address);

export const Params = createContext<Record<string, string>>({});
// biome-ignore lint/suspicious/noExplicitAny: callers name the params they expect
export const useParams = (): any => useContext(Params);
const navigate = (to: string, _options?: object) => go(to);
export const useNavigate = () => navigate;
export const useLocation = () => {
  const { pathname, search, hash } = new URL(useAddress(), "http://demo");
  return { pathname, search, hash };
};
export function useSearchParams() {
  const { search } = useLocation();
  const params = useMemo(() => new URLSearchParams(search), [search]);
  const set = useRef((next: Record<string, string>, _options?: object) => {
    const query = new URLSearchParams(next).toString();
    go(address().split(/[?#]/)[0] + (query && `?${query}`));
  });
  return [params, set.current] as const;
}
export function useBlocker(when: boolean | (() => boolean)) {
  const latest = useRef(when);
  latest.current = when;
  const [held, setHeld] = useState<{ go: () => void } | null>(null);
  useEffect(() => {
    const block: Block = {
      active: () =>
        typeof latest.current === "function"
          ? latest.current()
          : latest.current,
      hold: (next) => setHeld({ go: next }),
    };
    blocks.add(block);
    return () => {
      blocks.delete(block);
    };
  }, []);
  return {
    state: held ? "blocked" : "unblocked",
    reset: () => setHeld(null),
    proceed: () => {
      setHeld(null);
      held?.go();
    },
  };
}
export function Navigate({ to }: { to: string; replace?: boolean }) {
  useEffect(() => jump(to), [to]);
  return null;
}
export function Link({
  to,
  ref,
  onClick,
  ...props
}: AnchorHTMLAttributes<HTMLAnchorElement> & {
  to: string;
  ref?: Ref<HTMLAnchorElement>;
}) {
  return (
    // biome-ignore lint/a11y/useValidAnchor: a link in the app; here it has no address to show
    <a
      {...props}
      ref={ref}
      href="#demo"
      onClick={(event) => {
        event.preventDefault();
        onClick?.(event);
        go(to);
      }}
    />
  );
}
