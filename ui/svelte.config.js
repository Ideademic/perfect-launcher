import { vitePreprocess } from "@sveltejs/vite-plugin-svelte";

export default {
  preprocess: vitePreprocess(),
  compilerOptions: {
    // m3e-* are real buttons (custom elements with their own roles and keyboard handling), so clicks on them need no
    // key handler. Only those two warnings are dropped for them; every other a11y warning still shows.
    warningFilter: (w) => !(["a11y_click_events_have_key_events", "a11y_no_static_element_interactions"].includes(w.code) && /<m3e-/.test(w.message)),
  },
};
