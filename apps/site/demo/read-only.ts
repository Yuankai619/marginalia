// The data layer for the parts of the app that would change something only the server can. They then show themselves
// the way they do on an exported site.
import { data as full } from "./data";

export const data = { ...full, editable: false };
