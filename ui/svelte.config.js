import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

export default {
  preprocess: vitePreprocess(),
  compilerOptions: {
    // m3e-* are real buttons (custom elements with their own roles and keyboard handling).
    warningFilter: (w) => !(w.code.startsWith("a11y") && /<m3e-/.test(w.message)),
  },
};
