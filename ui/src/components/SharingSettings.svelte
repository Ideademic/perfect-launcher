<script lang="ts">
  // Settings → Sharing: who you are (username, friend key, key backup), your friends, and (Advanced) relays and servers.
  import { api } from "../lib/api";
  import { app, refreshSharing, saveSettings, toast } from "../lib/state.svelte";
  import { acceptRequest, friendName, ignoreRequest } from "../lib/shareActions.svelte";
  import { formatAgo, formatDate, t } from "../lib/i18n/index.svelte";
  import Field from "./Field.svelte";
  import Prompt from "./Prompt.svelte";

  let sharing = $derived(app.sharing);
  let me = $derived(sharing?.identity ?? null);
  let username = $state("");
  $effect(() => { username = me?.username ?? ""; });
  let friendKey = $state("");
  let busy = $state(false);

  async function run(f: () => Promise<unknown>, ok?: string) {
    busy = true;
    try { await f(); await refreshSharing(); if (ok) toast(ok); return true; }
    catch (e) { toast(String(e), true); return false; }
    finally { busy = false; }
  }
  const saveName = () => username.trim() && username.trim() !== me?.username && run(() => api.sharingSetUsername(username.trim()), t("sharing.settings.nameSaved"));
  async function addFriend() {
    if (!friendKey.trim()) return;
    if (await run(() => api.sharingAddFriend(friendKey.trim()), t("sharing.settings.friendAdded"))) friendKey = "";
  }
  function copy(text: string, msg: string) { navigator.clipboard.writeText(text); toast(msg); }
  const short = (npub: string) => (npub.length > 24 ? `${npub.slice(0, 14)}…${npub.slice(-8)}` : npub);

  // ---------- key backup ----------
  let revealing = $state<"ask" | "shown" | null>(null);
  let secret = $state("");
  async function reveal() {
    try { secret = await api.sharingSecret(); revealing = "shown"; } catch (e) { toast(String(e), true); revealing = null; }
  }
  function closeSecret() { secret = ""; revealing = null; }
  let importing = $state(false);
  let importKey = $state("");
  async function importSecret() {
    if (!importKey.trim()) return;
    if (await run(() => api.sharingImportSecret(importKey.trim()), t("sharing.settings.restored"))) { importing = false; importKey = ""; }
  }
  let removing = $state<{ pubkey: string; name: string } | null>(null);

  // ---------- advanced ----------
  let advanced = $state(false);
  const lines = (s: string) => s.split(/[\s,]+/).map((x) => x.trim()).filter(Boolean);
  const DEFAULT_RELAYS = ["wss://nos.lol", "wss://relay.primal.net", "wss://relay.snort.social", "wss://offchain.pub", "wss://relay.nostr.net"];
  const DEFAULT_SERVERS = ["https://nostr.download", "https://blossom.yakihonne.com", "https://blossom.ditto.pub", "https://files.sovbit.host", "https://blossom.data.haus"];
  const restoreDefaults = () => saveSettings({ share_relays: DEFAULT_RELAYS, share_servers: DEFAULT_SERVERS });
</script>

<section>
  <h3>{t("sharing.settings.you")}</h3>
  {#if !sharing}
    <m3e-loading-indicator></m3e-loading-indicator>
  {:else if !me}
    <p class="note">{t("sharing.settings.notSetUp")}</p>
    <div><m3e-button variant="filled" onclick={() => (app.sharingSetup = true)}><m3e-icon variant="rounded" slot="icon" name="group_add"></m3e-icon>{t("sharing.settings.setUp")}</m3e-button></div>
  {:else}
    <Field label={t("sharing.username")} hint={t("sharing.settings.usernameHint")}>
      <input bind:value={username} maxlength="32" onchange={saveName} onkeydown={(e) => e.key === "Enter" && saveName()} />
    </Field>
    <div class="keybox">
      <div class="grow">
        <span class="label">{t("sharing.settings.yourKey")}</span>
        <code title={me.npub}>{me.npub}</code>
        <span class="note small">{t("sharing.settings.yourKeyHint")}</span>
      </div>
      <m3e-button variant="tonal" size="small" onclick={() => copy(me!.npub, t("sharing.settings.keyCopied"))}><m3e-icon variant="rounded" slot="icon" name="content_copy"></m3e-icon>{t("common.copy")}</m3e-button>
    </div>
    <div class="status" class:off={sharing.connected === 0}>
      <span class="dot"></span>{sharing.connected ? t("sharing.settings.connected", { connected: sharing.connected, total: sharing.relays }) : t("sharing.settings.offline")}
    </div>
    <div class="row wrap">
      <span class="tool"><span>{t("sharing.settings.backup")}</span><span class="note small">{t("sharing.settings.backupHint")}</span></span>
      <div class="buttons">
        <m3e-button variant="outlined" size="small" onclick={() => (revealing = "ask")}>{t("sharing.settings.showSecret")}</m3e-button>
        <m3e-button variant="outlined" size="small" onclick={() => (importing = true)}>{t("sharing.settings.useSecret")}</m3e-button>
      </div>
    </div>
  {/if}
</section>

{#if me && sharing?.requests.length}
  <section>
    <h3>{t("friendRequests.title")}</h3>
    <p class="note">{t("friendRequests.hint")}</p>
    <ul class="friends">
      {#each sharing.requests as r (r.pubkey)}
        <li>
          <span class="avatar">{(r.username || "?").slice(0, 1).toUpperCase()}</span>
          <span class="who">
            <b title={r.npub}>{r.username || short(r.npub)}</b>
            <span class="note small">{t("friendRequests.sent", { when: formatAgo(r.at * 1000, app.now) })}</span>
          </span>
          <m3e-button variant="text" size="small" onclick={() => ignoreRequest(r)}>{t("friendRequests.ignore")}</m3e-button>
          <m3e-button variant="tonal" size="small" onclick={() => acceptRequest(r)}><m3e-icon variant="rounded" slot="icon" name="person_add"></m3e-icon>{t("friendRequests.add")}</m3e-button>
        </li>
      {/each}
    </ul>
  </section>
{/if}

{#if me}
  <section>
    <h3>{t("sharing.settings.friends")}</h3>
    <p class="note">{t("sharing.settings.friendsHint")}</p>
    <div class="add">
      <input placeholder="npub1…" bind:value={friendKey} aria-label={t("sharing.settings.friendKey")} onkeydown={(e) => e.key === "Enter" && addFriend()} autocomplete="off" spellcheck="false" />
      <m3e-button variant="filled" disabled={busy || !friendKey.trim()} onclick={addFriend}><m3e-icon variant="rounded" slot="icon" name="person_add"></m3e-icon>{t("sharing.settings.addFriend")}</m3e-button>
    </div>
    {#if sharing!.friends.length === 0}
      <p class="note">{t("sharing.settings.noFriends")}</p>
    {:else}
      <ul class="friends">
        {#each sharing!.friends as f (f.pubkey)}
          <li class:waiting={!f.mutual}>
            <span class="avatar">{(f.username ?? "?").slice(0, 1).toUpperCase()}</span>
            <span class="who">
              <b>{f.mutual ? friendName(f.username) : (f.username ?? short(f.npub))}</b>
              <span class="note small">{f.mutual ? t("sharing.settings.friendSince", { date: formatDate(new Date(f.added * 1000)) }) : t("sharing.settings.waiting")}</span>
            </span>
            <m3e-icon-button aria-label={t("sharing.settings.copyTheirKey")} title={t("sharing.settings.copyTheirKey")} onclick={() => copy(f.npub, t("sharing.settings.keyCopied"))}><m3e-icon variant="rounded" name="content_copy"></m3e-icon></m3e-icon-button>
            <m3e-icon-button aria-label={t("sharing.settings.removeFriend")} title={t("sharing.settings.removeFriend")} onclick={() => (removing = { pubkey: f.pubkey, name: f.username ?? short(f.npub) })}><m3e-icon variant="rounded" name="person_remove"></m3e-icon></m3e-icon-button>
          </li>
        {/each}
      </ul>
    {/if}
  </section>
{/if}

<section>
  <button class="adv" onclick={() => (advanced = !advanced)} aria-expanded={advanced}><m3e-icon variant="rounded" name={advanced ? "expand_less" : "expand_more"}></m3e-icon>{t("sharing.settings.advanced")}</button>
  {#if advanced}
    <p class="warn"><m3e-icon variant="rounded" name="warning"></m3e-icon><span>{t("sharing.settings.advancedWarning")}</span></p>
    <Field label={t("sharing.settings.relays")} hint={t("sharing.settings.relaysHint")}>
      <textarea rows="5" spellcheck="false" value={(app.settings?.share_relays ?? []).join("\n")} onchange={(e) => saveSettings({ share_relays: lines((e.target as HTMLTextAreaElement).value) })}></textarea>
    </Field>
    <Field label={t("sharing.settings.servers")} hint={t("sharing.settings.serversHint")}>
      <textarea rows="5" spellcheck="false" value={(app.settings?.share_servers ?? []).join("\n")} onchange={(e) => saveSettings({ share_servers: lines((e.target as HTMLTextAreaElement).value) })}></textarea>
    </Field>
    <div><m3e-button variant="outlined" size="small" onclick={restoreDefaults}>{t("sharing.settings.restoreDefaults")}</m3e-button></div>
  {/if}
</section>

{#if revealing === "ask"}
  <Prompt icon="key" title={t("sharing.settings.secretTitle")} onclose={closeSecret}>
    <p>{t("sharing.settings.secretWarning")}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={closeSecret}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={reveal}>{t("sharing.settings.showIt")}</m3e-button>
    {/snippet}
  </Prompt>
{:else if revealing === "shown"}
  <Prompt icon="key" title={t("sharing.settings.secretTitle")} onclose={closeSecret}>
    <p>{t("sharing.settings.secretKeep")}</p>
    <code class="secret">{secret}</code>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => copy(secret, t("sharing.settings.secretCopied"))}>{t("common.copy")}</m3e-button>
      <m3e-button variant="filled" onclick={closeSecret}>{t("common.done")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}
{#if importing}
  <Prompt icon="restore" title={t("sharing.settings.useSecretTitle")} onclose={() => { importing = false; importKey = ""; }} onsubmit={importSecret}>
    <p>{t("sharing.settings.useSecretWarning")}</p>
    <input class="secret-in" type="password" placeholder="nsec1…" bind:value={importKey} autocomplete="off" spellcheck="false" aria-label={t("sharing.settings.secretTitle")} />
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => { importing = false; importKey = ""; }}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" disabled={busy || !importKey.trim()} onclick={importSecret}>{t("sharing.settings.replace")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}
{#if removing}
  {@const r = removing}
  <Prompt icon="person_remove" title={t("sharing.settings.removeTitle", { name: r.name })} onclose={() => (removing = null)}>
    <p>{t("sharing.settings.removeText")}</p>
    {#snippet actions()}
      <m3e-button variant="text" onclick={() => (removing = null)}>{t("common.cancel")}</m3e-button>
      <m3e-button variant="filled" onclick={() => { removing = null; run(() => api.sharingRemoveFriend(r.pubkey)); }}>{t("sharing.settings.removeFriend")}</m3e-button>
    {/snippet}
  </Prompt>
{/if}

<style>
  section { display: flex; flex-direction: column; gap: 18px; padding: 20px; border-radius: 28px; background: var(--md-sys-color-surface-container-low); }
  h3 { margin: 0; font-size: 16px; font-weight: 600; color: var(--md-sys-color-primary); }
  .note { margin: 0; font-size: 14px; color: var(--md-sys-color-on-surface-variant); line-height: 1.45; }
  .small { font-size: 12px; }
  .row { display: flex; align-items: center; justify-content: space-between; gap: 12px; font-size: 15px; }
  .wrap { flex-wrap: wrap; }
  .tool { display: flex; flex-direction: column; gap: 2px; min-width: 0; flex: 1 1 220px; }
  .buttons { display: flex; gap: 8px; flex-wrap: wrap; }
  .keybox { display: flex; align-items: center; gap: 12px; padding: 14px 16px; border-radius: 20px; background: var(--md-sys-color-surface-container); }
  .keybox .grow { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 4px; }
  .label { font-size: 13px; font-weight: 500; color: var(--md-sys-color-on-surface-variant); }
  code { font: 13px ui-monospace, Menlo, monospace; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; user-select: all; }
  .status { display: flex; align-items: center; gap: 8px; font-size: 13px; color: var(--md-sys-color-on-surface-variant); }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--md-sys-color-primary); }
  .status.off .dot { background: var(--md-sys-color-error); }
  .add { display: flex; gap: 8px; align-items: center; flex-wrap: wrap; }
  .add input, .secret-in {
    flex: 1 1 240px; font: 14px ui-monospace, Menlo, monospace; height: 48px; padding: 0 16px; border-radius: 16px; border: 2px solid transparent; outline: 0;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); min-width: 0;
  }
  .add input:focus, .secret-in:focus { border-color: var(--md-sys-color-primary); }
  .friends { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .friends li { display: flex; align-items: center; gap: 12px; padding: 8px 8px 8px 12px; border-radius: 18px; background: var(--md-sys-color-surface-container); }
  .avatar { width: 40px; height: 40px; border-radius: 14px; display: grid; place-items: center; font-weight: 600; flex: none;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); }
  .waiting .avatar { background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface-variant); }
  .who { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 2px; font-size: 14px; }
  .who b { font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .waiting .who b { color: var(--md-sys-color-on-surface-variant); }
  .adv { display: flex; align-items: center; gap: 6px; font: inherit; font-weight: 600; font-size: 16px; background: none; border: 0; padding: 0; cursor: pointer; color: var(--md-sys-color-primary); }
  .warn { margin: 0; display: flex; gap: 10px; padding: 12px 14px; border-radius: 16px; font-size: 13px; line-height: 1.45;
    background: var(--md-sys-color-tertiary-container); color: var(--md-sys-color-on-tertiary-container); --m3e-icon-size: 20px; }
  .warn m3e-icon { flex: none; }
  textarea { font: 13px ui-monospace, Menlo, monospace; padding: 12px 16px; border-radius: 16px; border: 2px solid transparent; outline: 0; resize: vertical;
    background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
  textarea:focus { border-color: var(--md-sys-color-primary); }
  .secret { display: block; white-space: normal; word-break: break-all; padding: 12px 14px; border-radius: 14px; background: var(--md-sys-color-surface-container-highest); color: var(--md-sys-color-on-surface); }
</style>
