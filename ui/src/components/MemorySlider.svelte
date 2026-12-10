<script lang="ts" module>
  import { api } from "../lib/api";
  let installed: Promise<number> | null = null;
  /** Installed memory in MB (0 when unknown), asked once per session. */
  export const systemMemory = () => (installed ??= api.systemMemory().catch(() => 0));
</script>

<script lang="ts">
  // Memory for the game, capped at what this computer has, with a warning when it's most of it.
  import { thisComputer } from "../lib/platform";
  import { formatGb, t } from "../lib/i18n/index.svelte";
  import Field from "./Field.svelte";

  let { value, onchange, label, hint }: { value: number; onchange: (mb: number) => void; label?: string; hint?: string } = $props();
  let total = $state(0);
  systemMemory().then((m) => (total = m));
  let shown = $state(0);
  $effect.pre(() => { shown = value; });

  const gb = (mb: number) => formatGb(mb);
  /** Up to the installed memory (whole 512 MB steps), or 16 GB when unknown. */
  let max = $derived(total > 0 ? Math.max(2048, Math.floor(total / 512) * 512) : 16384);
  let tooMuch = $derived(total > 0 && shown > total * 0.75);
</script>

<Field label={total ? t("memory.labelOfTotal", { label: label ?? t("memory.memory"), amount: gb(shown), total: gb(total) }) : t("memory.label", { label: label ?? t("memory.memory"), amount: gb(shown) })} {hint}>
  <input type="range" class="range" min="1024" {max} step="512" value={Math.min(shown, max)}
         oninput={(e) => (shown = +(e.target as HTMLInputElement).value)}
         onchange={(e) => onchange(+(e.target as HTMLInputElement).value)} />
</Field>
{#if tooMuch}
  <p class="warn"><m3e-icon variant="rounded" name="warning"></m3e-icon>{t("memory.tooMuch", { computer: thisComputer() })}</p>
{/if}

<style>
  .warn { display: flex; gap: 8px; align-items: flex-start; margin: -8px 0 0; font-size: 13px; color: var(--md-sys-color-error); --m3e-icon-size: 18px; }
</style>
