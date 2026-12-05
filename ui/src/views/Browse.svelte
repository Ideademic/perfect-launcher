<script lang="ts"></script>

<div class="page">
  <header data-tauri-drag-region><m3e-heading variant="headline" size="large" emphasized>Browse</m3e-heading></header>
  <div class="soon">
    <m3e-icon variant="rounded" name="explore" class="big"></m3e-icon>
    <p>Modrinth and CurseForge search, mods and modpacks, lands here next.</p>
  </div>
</div>

<style>
  .page { height: 100%; display: flex; flex-direction: column; }
  header { padding: 28px 28px 12px; }
  .soon { flex: 1; display: grid; place-content: center; justify-items: center; gap: 12px; color: var(--md-sys-color-on-surface-variant); }
  .big { --m3e-icon-size: 64px; color: var(--md-sys-color-primary); }
</style>
