<script lang="ts" module>
  import { api, type SystemJava } from "../lib/api";
  let cache: Promise<SystemJava[]> | null = null;
  /** Installed Javas, looked up once per session (`fresh` looks again). */
  export function systemJavas(fresh = false): Promise<SystemJava[]> {
    if (fresh || !cache) cache = api.listSystemJavas().catch(() => []);
    return cache;
  }
</script>

<script lang="ts">
  // Pick the Java to play with: Automatic, one of the Javas on this computer, or any other (Browse…).
  import { pickJavaPath } from "../lib/api";
  import { toast } from "../lib/state.svelte";
  import { archLabel } from "../lib/platform";
  import { t } from "../lib/i18n/index.svelte";
  import Field from "./Field.svelte";

  let { value, onchange, label = "Java", hint, automatic }: {
    value: string | null; onchange: (path: string | null) => void; label?: string; hint?: string; automatic?: string;
  } = $props();

  const AUTO = "", BROWSE = "\u0000browse";
  let javas = $state<SystemJava[]>([]);
  /** A Java picked with Browse…, for its description. */
  let picked = $state<SystemJava | null>(null);
  systemJavas().then((j) => (javas = j));

  const describe = (j: SystemJava) => {
    const arch = archLabel(j.arch);
    return `Java ${j.major} · ${j.vendor ?? "Java"} ${j.version}${arch ? ` (${arch})` : ""}`;
  };
  /** The current value when it isn't one of the detected Javas. */
  let other = $derived(value && !javas.some((j) => j.path === value) ? value : null);

  async function choose(e: Event) {
    const sel = e.target as HTMLSelectElement;
    if (sel.value !== BROWSE) { onchange(sel.value || null); return; }
    sel.value = value ?? AUTO;
    const path = await pickJavaPath();
    if (!path) return;
    try {
      const j = await api.checkJava(path);
      picked = j;
      onchange(j.path);
    } catch (err) { toast(String(err), true); }
  }
</script>

<Field {label} {hint}>
  <select value={value ?? AUTO} onchange={choose}>
    <option value={AUTO}>{automatic ?? t("java.automatic")}</option>
    {#each javas as j (j.path)}<option value={j.path}>{describe(j)}</option>{/each}
    {#if other}<option value={other}>{picked?.path === other ? describe(picked) : other}</option>{/if}
    <option value={BROWSE}>{t("java.browse")}</option>
  </select>
</Field>
