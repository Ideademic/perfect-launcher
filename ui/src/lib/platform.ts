// Platform-correct wording in one place: Finder or Explorer, Mac or PC, Trash or Recycle Bin.
// Functions (not constants) so they follow the active language.
import { t } from "./i18n/index.svelte";

const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
export const isWindows = /Windows/i.test(ua);
export const isMac = /Mac OS X|Macintosh/i.test(ua) && !isWindows;

/** "Finder" / "Explorer" / "the file manager". */
export const fileManager = () => (isMac ? t("platform.finder") : isWindows ? t("platform.explorer") : t("platform.fileManager"));
/** "Show in Finder" / "Show in Explorer". */
export const showInFiles = () => (isMac ? t("platform.showInFinder") : isWindows ? t("platform.showInExplorer") : t("platform.showInFolder"));
/** "this Mac" / "this PC". */
export const thisComputer = () => (isMac ? t("platform.thisMac") : isWindows ? t("platform.thisPc") : t("platform.thisComputer"));
/** "Trash" / "Recycle Bin". */
export const trashName = () => (isWindows ? t("platform.recycleBin") : t("platform.trash"));
/** "Moved to Trash" / "Moved to the Recycle Bin". */
export const movedToTrash = () => (isWindows ? t("platform.movedToRecycleBin") : t("platform.movedToTrash"));
/** "Cmd" / "Ctrl" for shortcut hints. */
export const modKey = isMac ? "⌘" : "Ctrl";

/** A Java's architecture in words: Apple Silicon / Intel on a Mac, nothing special on Windows. */
export function archLabel(arch: string): string {
  if (isMac) return arch === "aarch64" ? t("platform.appleSilicon") : arch === "x86_64" ? t("platform.intel") : arch;
  if (isWindows) return arch === "x86_64" ? "" : arch === "aarch64" ? t("platform.arm") : arch;
  return arch;
}
