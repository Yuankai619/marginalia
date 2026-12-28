// The behaviour behind the app's buttons, dialogs, menus and hints, in place of @base-ui/react: the part of it that
// apps/web/src/components/ui uses, at a tenth of the size. The look comes from the app's own components.
import {
  type ComponentProps,
  cloneElement,
  createContext,
  type ReactElement,
  type ReactNode,
  type RefObject,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
} from "react";
import { createPortal } from "react-dom";

type State = {
  open: boolean;
  set: (open: boolean) => void;
  id: string;
  anchor: RefObject<HTMLElement | null>;
};
const Context = createContext<State>({
  open: false,
  set: () => {},
  id: "",
  anchor: { current: null },
});

function Root({
  open: held,
  onOpenChange,
  children,
}: {
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
  modal?: boolean;
  children?: ReactNode;
}) {
  const [own, setOwn] = useState(false);
  const id = useId();
  const anchor = useRef<HTMLElement>(null);
  const set = (next: boolean) => {
    setOwn(next);
    onOpenChange?.(next);
  };
  return (
    <Context.Provider value={{ open: held ?? own, set, id, anchor }}>
      {children}
    </Context.Provider>
  );
}

function Portal({ children }: { children?: ReactNode }) {
  const { open } = useContext(Context);
  return open ? createPortal(children, document.body) : null;
}

type Rendered = ComponentProps<"button"> & { render?: ReactElement };
function trigger(popup: "dialog" | "menu") {
  return function Trigger({ render, children, onClick, ...props }: Rendered) {
    const { open, set, id, anchor } = useContext(Context);
    const all = {
      ...props,
      ref: anchor,
      "aria-haspopup": popup,
      "aria-expanded": open,
      "aria-controls": open ? id : undefined,
      onClick: (event: React.MouseEvent<HTMLButtonElement>) => {
        onClick?.(event);
        set(!open);
      },
    };
    return render ? (
      cloneElement(render, {
        ...(all as object),
        ...(children !== undefined && { children }),
      })
    ) : (
      <button type="button" {...(all as ComponentProps<"button">)}>
        {children}
      </button>
    );
  };
}

const EDGE = 8;
/** Beside its trigger, turned to the side with room and kept inside the window. */
function Positioner({
  side = "bottom",
  align = "center",
  sideOffset = 0,
  collisionPadding: _,
  className,
  children,
}: {
  side?: "top" | "bottom" | "left" | "right";
  align?: "start" | "center" | "end";
  sideOffset?: number;
  collisionPadding?: number;
  className?: string;
  children?: ReactNode;
}) {
  const { anchor } = useContext(Context);
  const box = useRef<HTMLDivElement>(null);
  useLayoutEffect(() => {
    const place = () => {
      const node = box.current;
      const from = anchor.current?.getBoundingClientRect();
      if (!node || !from) return;
      const above = from.top - sideOffset - EDGE;
      const below = innerHeight - from.bottom - sideOffset - EDGE;
      const { offsetWidth: width, offsetHeight: height } = node;
      const up =
        side === "top"
          ? above >= height || above > below
          : below < height && above > below;
      const left =
        align === "start"
          ? from.left
          : align === "end"
            ? from.right - width
            : from.left + (from.width - width) / 2;
      node.style.setProperty("--available-height", `${up ? above : below}px`);
      node.style.left = `${Math.max(EDGE, Math.min(left, innerWidth - width - EDGE))}px`;
      node.style.top = up ? "auto" : `${from.bottom + sideOffset}px`;
      node.style.bottom = up
        ? `${innerHeight - from.top + sideOffset}px`
        : "auto";
    };
    place();
    const observer = new ResizeObserver(place);
    if (box.current) observer.observe(box.current);
    addEventListener("resize", place);
    addEventListener("scroll", place, true);
    return () => {
      observer.disconnect();
      removeEventListener("resize", place);
      removeEventListener("scroll", place, true);
    };
  }, [anchor, side, align, sideOffset]);
  return (
    <div ref={box} className={`fixed ${className ?? ""}`}>
      {children}
    </div>
  );
}

const FIELDS =
  "input:not([disabled]), textarea:not([disabled]), select:not([disabled])";
const FOCUSABLE = `${FIELDS}, button:not([disabled]), a[href]`;

/** Closes on Escape and on a press elsewhere, and hands the focus back. */
function useDismiss(popup: RefObject<HTMLElement | null>, outside = true) {
  const { set, anchor } = useContext(Context);
  const latest = useRef(set);
  latest.current = set;
  useEffect(() => {
    const close = () => {
      latest.current(false);
      anchor.current?.focus();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented) return;
      event.preventDefault();
      close();
    };
    const press = (event: Event) => {
      const at = event.target as Node;
      if (!popup.current?.contains(at) && !anchor.current?.contains(at))
        latest.current(false);
    };
    document.addEventListener("keydown", key);
    if (outside) document.addEventListener("pointerdown", press);
    return () => {
      document.removeEventListener("keydown", key);
      document.removeEventListener("pointerdown", press);
    };
  }, [popup, anchor, outside]);
}

function PopoverPopup(props: ComponentProps<"div">) {
  const { id } = useContext(Context);
  const popup = useRef<HTMLDivElement>(null);
  useDismiss(popup);
  useEffect(
    () =>
      (
        popup.current?.querySelector<HTMLElement>(FOCUSABLE) ?? popup.current
      )?.focus(),
    [],
  );
  return <div role="dialog" tabIndex={-1} {...props} id={id} ref={popup} />;
}

function MenuPopup(props: ComponentProps<"div">) {
  const { id, set } = useContext(Context);
  const popup = useRef<HTMLDivElement>(null);
  useDismiss(popup);
  const items = () => [
    ...(popup.current?.querySelectorAll<HTMLElement>(
      "[role=menuitem]:not([aria-disabled=true])",
    ) ?? []),
  ];
  useEffect(() => items()[0]?.focus(), []);
  return (
    <div
      {...props}
      id={id}
      ref={popup}
      role="menu"
      tabIndex={-1}
      onKeyDown={(event) => {
        const all = items();
        const now = all.indexOf(document.activeElement as HTMLElement);
        const to = {
          ArrowDown: (now + 1) % all.length,
          ArrowUp: (now - 1 + all.length) % all.length,
          Home: 0,
          End: all.length - 1,
        }[event.key];
        if (event.key === "Tab") set(false);
        if (to === undefined) return;
        event.preventDefault();
        all[to]?.focus();
      }}
    />
  );
}

function Item({
  disabled,
  onClick,
  ...props
}: ComponentProps<"div"> & { disabled?: boolean }) {
  const { set, anchor } = useContext(Context);
  const [lit, setLit] = useState(false);
  const choose = (event: React.MouseEvent<HTMLDivElement>) => {
    if (disabled) return;
    set(false);
    anchor.current?.focus();
    onClick?.(event);
  };
  return (
    <div
      {...props}
      role="menuitem"
      tabIndex={-1}
      aria-disabled={disabled}
      data-disabled={disabled ? "" : undefined}
      data-highlighted={lit ? "" : undefined}
      onFocus={() => setLit(true)}
      onBlur={() => setLit(false)}
      onPointerMove={(event) => event.currentTarget.focus()}
      onKeyDown={(event) => {
        if (event.key !== "Enter" && event.key !== " ") return;
        event.preventDefault();
        event.currentTarget.click();
      }}
      onClick={choose}
    />
  );
}

const Titles = createContext({ title: "", description: "" });
/** Open dialogs, the newest last. Only that one can be used. */
const stack: HTMLElement[] = [];
function onlyNewest() {
  const top = stack.at(-1);
  for (const node of document.body.children)
    if (node instanceof HTMLElement && node.id !== "hand")
      node.inert = !!top && !node.contains(top);
}

function DialogPopup({ children, ...props }: ComponentProps<"div">) {
  const { id } = useContext(Context);
  const popup = useRef<HTMLDivElement>(null);
  const [before] = useState(() => document.activeElement);
  useLayoutEffect(() => {
    const node = popup.current;
    if (!node) return;
    stack.push(node);
    onlyNewest();
    if (!node.contains(document.activeElement))
      (
        node.querySelector<HTMLElement>(FIELDS) ??
        node.querySelector<HTMLElement>(FOCUSABLE) ??
        node
      ).focus();
    return () => {
      stack.splice(stack.indexOf(node), 1);
      onlyNewest();
      if (before instanceof HTMLElement) before.focus();
    };
  }, [before]);
  const { set } = useContext(Context);
  return (
    <Titles.Provider value={{ title: `${id}t`, description: `${id}d` }}>
      <div
        role="dialog"
        aria-modal
        aria-labelledby={props["aria-label"] ? undefined : `${id}t`}
        tabIndex={-1}
        {...props}
        ref={popup}
        onKeyDown={(event) => {
          if (event.key === "Escape" && !event.defaultPrevented) {
            event.preventDefault();
            event.stopPropagation();
            set(false);
          }
          if (event.key !== "Tab") return;
          const all = [
            ...event.currentTarget.querySelectorAll<HTMLElement>(FOCUSABLE),
          ].filter((node) => node.checkVisibility());
          const edge = event.shiftKey ? all[0] : all.at(-1);
          if (document.activeElement !== edge) return;
          event.preventDefault();
          (event.shiftKey ? all.at(-1) : all[0])?.focus();
        }}
      >
        {children}
      </div>
    </Titles.Provider>
  );
}
function Backdrop(props: ComponentProps<"div">) {
  const { set } = useContext(Context);
  return <div {...props} aria-hidden onClick={() => set(false)} />;
}
function Close(props: ComponentProps<"button">) {
  const { set } = useContext(Context);
  return <button type="button" {...props} onClick={() => set(false)} />;
}
const Title = (props: ComponentProps<"h2">) => (
  <h2 {...props} id={useContext(Titles).title} />
);
const Description = (props: ComponentProps<"p">) => (
  <p {...props} id={useContext(Titles).description} />
);

/** Shows after the pointer rests or the keyboard arrives; touch has no hints. */
function HintTrigger({ render }: { render: ReactElement }) {
  const { open, set, id, anchor } = useContext(Context);
  const timer = useRef(0);
  const child = render as ReactElement<Record<string, unknown>>;
  const show = (ms: number) => {
    clearTimeout(timer.current);
    timer.current = window.setTimeout(() => set(true), ms);
  };
  const hide = () => {
    clearTimeout(timer.current);
    set(false);
  };
  useEffect(() => () => clearTimeout(timer.current), []);
  const given = (child as unknown as { ref?: unknown }).ref ?? child.props.ref;
  return cloneElement(child, {
    "aria-describedby": open ? id : undefined,
    ref: (node: HTMLElement | null) => {
      anchor.current = node;
      if (typeof given === "function") given(node);
      else if (given) (given as { current: unknown }).current = node;
    },
    onPointerEnter: (event: React.PointerEvent) =>
      event.pointerType === "mouse" && show(300),
    onPointerLeave: hide,
    onPointerDown: hide,
    onFocus: (event: React.FocusEvent) =>
      event.target.matches(":focus-visible") && show(300),
    onBlur: hide,
  });
}
const HintPopup = (props: ComponentProps<"div">) => (
  <div {...props} id={useContext(Context).id} role="tooltip" />
);

export const Button = (props: ComponentProps<"button">) => (
  <button type="button" {...props} />
);
export const Dialog = {
  Root,
  Portal,
  Backdrop,
  Popup: DialogPopup,
  Title,
  Description,
  Close,
};
export const Popover = {
  Root,
  Trigger: trigger("dialog"),
  Portal,
  Positioner,
  Popup: PopoverPopup,
};
export const Menu = {
  Root,
  Trigger: trigger("menu"),
  Portal,
  Positioner,
  Popup: MenuPopup,
  Item,
};
export const Tooltip = {
  Provider: ({ children }: { children?: ReactNode; delay?: number }) =>
    children,
  Root,
  Trigger: HintTrigger,
  Portal,
  Positioner,
  Popup: HintPopup,
};
