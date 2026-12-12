// Accepting and declining packs friends shared (the Library's grayed rows), and their errors.
import { api, SHARE_GONE, type FriendRequest, type IncomingShare } from "./api";
import { t } from "./i18n/index.svelte";
import { packReady } from "./instanceActions";
import { reviewImport } from "./sources.svelte";
import { app, launch, refreshInstances, refreshSharing, toast } from "./state.svelte";
import { notify, startTask } from "./inbox.svelte";

/** Shares being accepted or declined right now, by share id. */
export const shareBusy = $state<Record<string, "accept" | "decline" | undefined>>({});

/** A sharing error as a sentence: "no server has it" names the friend to ask. */
export function shareError(e: unknown, friend: string): string {
  return String(e) === SHARE_GONE ? t("sharing.gone", { name: friend || t("sharing.yourFriend") }) : String(e);
}

export async function acceptShare(inc: IncomingShare) {
  shareBusy[inc.share_id] = "accept";
  const task = startTask();
  const friend = friendName(inc.from_name);
  try {
    const r = await api.shareAccept(inc.share_id, inc.from);
    await Promise.all([refreshInstances(), refreshSharing()]);
    notify(task, "share-accepted", "packs", { name: r.instance.name, friend, instance: r.instance.id });
    app.view = "library"; app.selected = r.instance.id;
    packReady(r.instance, "imported", r.manual.length, launch);
    reviewImport(r);
  } catch (e) {
    const error = shareError(e, inc.from_name);
    toast(error, true);
    notify(task, "share-accept-failed", "problems", { name: inc.name, friend, error }, { failed: true });
  }
  finally { shareBusy[inc.share_id] = undefined; }
}

export async function declineShare(inc: IncomingShare) {
  shareBusy[inc.share_id] = "decline";
  try {
    await api.shareDecline(inc.share_id, inc.from);
    await refreshSharing();
    toast(t("sharing.declined", { name: inc.name }));
  } catch (e) { toast(String(e), true); }
  finally { shareBusy[inc.share_id] = undefined; }
}

/** Add someone who sent a friend request (their hello is answered, so it's mutual at once). */
export async function acceptRequest(r: FriendRequest) {
  try {
    await api.sharingAddFriend(r.pubkey);
    await refreshSharing();
    toast(t("friendRequests.added", { name: friendName(r.username) }));
  } catch (e) { toast(String(e), true); }
}

/** Ignore a friend request: later hellos from that key stay silent. */
export async function ignoreRequest(r: FriendRequest) {
  try {
    await api.sharingIgnoreRequest(r.pubkey);
    await refreshSharing();
    toast(t("friendRequests.ignored", { name: friendName(r.username) }));
  } catch (e) { toast(String(e), true); }
}

/** A friend's name for the UI, or a placeholder until their hello arrives. */
export const friendName = (name: string | null | undefined) => name || t("sharing.unnamedFriend");
