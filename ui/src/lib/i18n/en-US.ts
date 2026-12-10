// TEMPORARY while strings are being extracted: merged into one file at the end.
import core from "./parts/core.en-US";
import a from "./parts/a.en-US";
import b from "./parts/b.en-US";
import c from "./parts/c.en-US";
import d from "./parts/d.en-US";
export default { ...core, ...a, ...b, ...c, ...d } as const;
