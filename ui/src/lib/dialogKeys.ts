// Shared dialog keyboard behaviour: Enter submits, Escape closes, the first field gets focus.

/** Whether an Enter keydown should submit the dialog (not in a textarea, not on a button, not while composing). */
export function isSubmitEnter(e: KeyboardEvent): boolean {
  if (e.key !== "Enter" || e.isComposing || e.shiftKey || e.altKey) return false;
  const t = e.target;
  if (!(t instanceof Element)) return true;
  if (t.closest("textarea, button, m3e-button, m3e-icon-button, m3e-menu-item, select, a[href]")) return false;
  if (t.closest("[data-no-submit]")) return false;
  if (t instanceof HTMLInputElement && ["checkbox", "radio", "file", "range", "color"].includes(t.type)) return false;
  return true;
}

/** Svelte action: focus the first text field (or select) inside the node once it's shown, else the
 *  dialog itself, so Enter isn't taken by the button behind it that opened the dialog. */
export function focusFirst(node: HTMLElement) {
  queueMicrotask(() => {
    if (node.contains(document.activeElement)) return;
    const f = node.querySelector<HTMLElement>("input:not([type=checkbox]):not([type=radio]):not([type=range]):not([type=file]):not([type=hidden]), textarea, select");
    if (f) { f.focus(); if (f instanceof HTMLInputElement) f.select(); }
    else { if (!node.hasAttribute("tabindex")) node.tabIndex = -1; node.focus({ preventScroll: true }); }
  });
}

/** Enter in a dialog without its own submit handler: press its main (filled, enabled) button. */
export function enterPressesPrimary(e: KeyboardEvent, dialogId: string): void {
  if (!isSubmitEnter(e)) return;
  const dialog = document.querySelector(`[role=dialog][aria-labelledby="${dialogId}"]`);
  const buttons = [...(dialog?.querySelectorAll<HTMLElement>('m3e-button[variant="filled"]') ?? [])]
    .filter((b) => !b.hasAttribute("disabled") && b.offsetParent !== null);
  const main = buttons[buttons.length - 1];
  if (main) { e.preventDefault(); main.click(); }
}
