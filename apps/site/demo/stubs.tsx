// The note renderer's math, raw HTML and diagrams: large, and not used by the notes in the demo.
const none = () => undefined;
export default none;

export function Mermaid({ code }: { code: string }) {
  return <pre>{code}</pre>;
}
