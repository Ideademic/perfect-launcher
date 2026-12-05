<script lang="ts">
  import type { Instance } from "../lib/api";
  let { instance, size = 56 }: { instance: Instance; size?: number } = $props();
  // Expressive shapes per loader so the list reads at a glance.
  const shapes: Record<string, string> = {
    vanilla: "28%", fabric: "50% 50% 50% 18%", quilt: "18% 50% 18% 50%", forge: "22%", neoforge: "50% 22% 50% 22%",
  };
  const icons: Record<string, string> = { vanilla: "grass", fabric: "texture", quilt: "grid_view", forge: "hardware", neoforge: "construction" };
</script>

<span class="badge {instance.loader.kind}" style:width="{size}px" style:height="{size}px" style:border-radius={shapes[instance.loader.kind]}>
  <m3e-icon variant="rounded" name={icons[instance.loader.kind]} filled></m3e-icon>
</span>

<style>
  .badge {
    display: grid; place-items: center; flex: none;
    transition: border-radius 500ms cubic-bezier(.2, 1.4, .4, 1);
    --m3e-icon-size: 28px;
  }
  .vanilla, .neoforge { background: var(--md-sys-color-primary-container); color: var(--md-sys-color-on-primary-container); }
  .fabric, .quilt { background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .forge { background: var(--md-sys-color-secondary-container); color: var(--md-sys-color-on-secondary-container); }
  :global(m3e-list-item:hover) .badge { border-radius: 50% !important; }
</style>
