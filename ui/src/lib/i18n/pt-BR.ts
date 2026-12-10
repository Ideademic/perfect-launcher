// TEMPORARY while strings are being translated: merged into one file at the end.
import type { Catalog } from "./translate";
import core from "./parts/core.pt-BR";
import a from "./parts/a.pt-BR";
import b from "./parts/b.pt-BR";
import c from "./parts/c.pt-BR";
import d from "./parts/d.pt-BR";
const messages: Catalog = { ...core, ...a, ...b, ...c, ...d };
export default messages;
