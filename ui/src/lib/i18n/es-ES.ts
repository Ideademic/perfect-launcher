// TEMPORARY while strings are being translated: merged into one file at the end.
import type { Catalog } from "./translate";
import core from "./parts/core.es-ES";
import a from "./parts/a.es-ES";
import b from "./parts/b.es-ES";
import c from "./parts/c.es-ES";
import d from "./parts/d.es-ES";
const messages: Catalog = { ...core, ...a, ...b, ...c, ...d };
export default messages;
