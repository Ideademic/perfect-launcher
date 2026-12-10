// TEMPORARY while strings are being translated: merged into one file at the end.
import type { Catalog } from "./translate";
import core from "./parts/core.es-419";
import a from "./parts/a.es-419";
import b from "./parts/b.es-419";
import c from "./parts/c.es-419";
import d from "./parts/d.es-419";
const messages: Catalog = { ...core, ...a, ...b, ...c, ...d };
export default messages;
