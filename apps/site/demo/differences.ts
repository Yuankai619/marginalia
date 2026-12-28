// Where Preact and React 19 differ and the app notices.
import { options } from "preact";

const before = options.vnode;
options.vnode = (vnode) => {
  const props = vnode.props as {
    ref?: unknown;
    style?: { aspectRatio?: unknown };
  };
  // Preact keeps `ref` away from function components; React passes it among the props.
  if (
    typeof vnode.type === "function" &&
    !("render" in (vnode.type.prototype ?? {})) &&
    vnode.ref
  ) {
    props.ref = vnode.ref;
    vnode.ref = null as never;
  }
  // Preact would make it a length in pixels.
  if (typeof props.style?.aspectRatio === "number")
    props.style = {
      ...props.style,
      aspectRatio: String(props.style.aspectRatio),
    };
  before?.(vnode);
};

// React runs the effects of a key press before the next one; Preact waits for a frame. By then the note editor
// holds newer text than the effect knows of, and the two would overwrite each other forever.
options.requestAnimationFrame = queueMicrotask;
