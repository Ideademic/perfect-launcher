// Platform-correct wording in one place: Finder or Explorer, Mac or PC, Trash or Recycle Bin.
const ua = typeof navigator !== "undefined" ? navigator.userAgent : "";
export const isWindows = /Windows/i.test(ua);
export const isMac = /Mac OS X|Macintosh/i.test(ua) && !isWindows;

/** "Finder" / "Explorer" / "the file manager". */
export const fileManager = isMac ? "Finder" : isWindows ? "Explorer" : "the file manager";
/** "Show in Finder" / "Show in Explorer". */
export const showInFiles = isMac ? "Show in Finder" : isWindows ? "Show in Explorer" : "Show in folder";
/** "this Mac" / "this PC". */
export const thisComputer = isMac ? "this Mac" : isWindows ? "this PC" : "this computer";
/** "Trash" / "Recycle Bin". */
export const trashName = isWindows ? "Recycle Bin" : "Trash";
/** "Moved to Trash" / "Moved to the Recycle Bin". */
export const movedToTrash = isWindows ? "Moved to the Recycle Bin" : "Moved to Trash";
/** "Cmd" / "Ctrl" for shortcut hints. */
export const modKey = isMac ? "⌘" : "Ctrl";

/** A Java's architecture in words: Apple Silicon / Intel on a Mac, nothing special on Windows. */
export function archLabel(arch: string): string {
  if (isMac) return arch === "aarch64" ? "Apple Silicon" : arch === "x86_64" ? "Intel" : arch;
  if (isWindows) return arch === "x86_64" ? "" : arch === "aarch64" ? "ARM" : arch;
  return arch;
}
