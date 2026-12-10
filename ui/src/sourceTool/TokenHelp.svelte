<script lang="ts">
  // How to make the two GitHub tokens: the write token for this tool, and the read-only one friends
  // paste into Settings → Sources.
  import { openUrl } from "../lib/api";
  import { t } from "../lib/i18n/index.svelte";

  let { which = "both", repo = null, filesRepo = null }: { which?: "write" | "read" | "both"; repo?: string | null; filesRepo?: string | null } = $props();
  const NEW_FINE = "https://github.com/settings/personal-access-tokens/new";
  const NEW_CLASSIC = "https://github.com/settings/tokens/new?scopes=repo&description=Perfect%20Source%20Tool";
  const repos = $derived(repo ? (filesRepo && filesRepo !== repo ? `${repo}, ${filesRepo}` : repo) : t("sourceTool.help.yourRepos"));
</script>

{#if which !== "read"}
  <div class="block">
    <h4>{t("sourceTool.help.writeTitle")}</h4>
    <ol>
      <li>{#each t("sourceTool.help.write1", { link: "\u0000" }).split("\u0000") as part, i}{#if i}<button class="st-link" onclick={() => openUrl(NEW_FINE)}>{t("sourceTool.help.newTokenPage")}</button>{/if}{part}{/each}</li>
      <li>{t("sourceTool.help.write2")}</li>
      <li>{t("sourceTool.help.write3")}</li>
      <li>{t("sourceTool.help.write4")}</li>
      <li>{t("sourceTool.help.write5")}</li>
    </ol>
    <p class="st-note">{#each t("sourceTool.help.classic", { link: "\u0000" }).split("\u0000") as part, i}{#if i}<button class="st-link" onclick={() => openUrl(NEW_CLASSIC)}>{t("sourceTool.help.classicLink")}</button>{/if}{part}{/each}</p>
    <p class="st-note">{t("sourceTool.help.stored")}</p>
  </div>
{/if}
{#if which !== "write"}
  <div class="block">
    <h4>{t("sourceTool.help.readTitle")}</h4>
    <ol>
      <li>{#each t("sourceTool.help.write1", { link: "\u0000" }).split("\u0000") as part, i}{#if i}<button class="st-link" onclick={() => openUrl(NEW_FINE)}>{t("sourceTool.help.newTokenPage")}</button>{/if}{part}{/each}</li>
      <li>{t("sourceTool.help.read2", { repos })}</li>
      <li>{t("sourceTool.help.read3")}</li>
      <li>{t("sourceTool.help.read4")}</li>
    </ol>
    <p class="st-note">{t("sourceTool.help.readNote")}</p>
  </div>
{/if}

<style>
  .block { display: flex; flex-direction: column; gap: 8px; }
  h4 { margin: 0; font-size: 15px; font-weight: 600; }
  ol { margin: 0; padding-left: 22px; display: flex; flex-direction: column; gap: 4px; font-size: 14px; line-height: 1.5; user-select: text; }
</style>
