// Like publish::slugify: lowercase letters, digits and '-' (and '.', '_' with `dots`), up to 64.
export const slugify = (s: string, dots = false) =>
  s.toLowerCase().replace(dots ? /[^a-z0-9._]+/g : /[^a-z0-9]+/g, "-").replace(/-+/g, "-").replace(/^[-.]+|[-.]+$/g, "").slice(0, 64).replace(/[-.]+$/, "");
