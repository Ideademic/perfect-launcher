<script lang="ts">
  // Files dropped with no instance to put them in, or that could be more than one kind:
  // ask which instance, and "Add as…" for each unclear file.
  import { kindIcon, type Dropped, type Kind } from "../lib/api";
  import { app } from "../lib/state.svelte";
  import Modal from "./Modal.svelte";
  import Field from "./Field.svelte";

  let { files, target, onadd, onclose }: {
    files: Dropped[]; target: string | null; onadd: (id: string, files: { path: string; kind: Kind }[]) => void; onclose: () => void;
  } = $props();
  const labels: Record<string, string> = { mod: "Mod", resourcepack: "Resource pack", shader: "Shader pack", datapack: "Data pack" };
  // svelte-ignore state_referenced_locally
  let into = $state(target ?? app.selected ?? app.instances[0]?.id ?? "");
  // svelte-ignore state_referenced_locally
  let kinds = $state<Record<string, Kind | "">>(Object.fromEntries(files.map((f) => [f.path, f.kind ?? (f.could_be.length === 1 ? f.could_be[0] : "")])));
  let ready = $derived(!!into && files.every((f) => kinds[f.path]));
  const add = () => { if (ready) onadd(into, files.map((f) => ({ path: f.path, kind: kinds[f.path] as Kind }))); };
</script>

<Modal title={files.length === 1 ? `Add ${files[0].name}` : `Add ${files.length} files`} {onclose} onsubmit={add} width={520}>
  {#if !target}
    <Field label="Add to instance">
      <select bind:value={into}>
        {#each app.instances as i (i.id)}<option value={i.id}>{i.name} · {i.minecraft}</option>{/each}
      </select>
    </Field>
  {/if}
  {#each files as f (f.path)}
    <div class="file">
      <m3e-icon variant="rounded" name={kinds[f.path] ? kindIcon(kinds[f.path]) : "help"}></m3e-icon>
      <span class="name" title={f.path}>{f.name}</span>
      {#if f.kind}
        <span class="kind">{labels[f.kind]}</span>
      {:else}
        <label class="as">Add as
          <select bind:value={kinds[f.path]}>
            <option value="" disabled>Choose…</option>
            {#each (f.could_be.length ? f.could_be : ["mod", "resourcepack", "shader", "datapack"]) as k}<option value={k}>{labels[k]}</option>{/each}
          </select>
        </label>
      {/if}
    </div>
  {/each}
  {#if files.some((f) => !f.kind)}
    <p class="muted">Perfect Launcher couldn't tell what {files.filter((f) => !f.kind).length === 1 ? "this file is" : "some files are"} from what's inside, so pick where {files.filter((f) => !f.kind).length === 1 ? "it goes" : "they go"}.</p>
  {/if}
  {#snippet actions()}
    <m3e-button variant="text" onclick={onclose}>Cancel</m3e-button>
    <m3e-button variant="filled" disabled={!ready} onclick={add}>Add</m3e-button>
  {/snippet}
</Modal>

<style>
  .file { display: flex; align-items: center; gap: 10px; padding: 8px 10px; border-radius: 14px; background: var(--md-sys-color-surface-container); }
  .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .kind { font-size: 12px; color: var(--md-sys-color-on-surface-variant); }
  .as { display: flex; align-items: center; gap: 6px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  select { font: inherit; font-size: 13px; height: 32px; border-radius: 10px; border: 0; padding: 0 8px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
  .muted { margin: 0; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
</style>
