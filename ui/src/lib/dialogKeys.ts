// Shared dialog behaviour: Enter submits, Escape closes, the first field gets focus, the rest of the app is inert (modalDialog).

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

// Open dialogs, bottom to top. Only the top one answers Escape/Enter, and only it is outside the inert area.
const stack: HTMLElement[] = [];
let inerted: HTMLElement[] = [];

/** Make everything outside the top dialog inert (except scrims and the toast). Recomputed whenever a dialog opens or
 *  closes, so a dialog that opens inside an area an earlier dialog made inert still works. */
function applyInert() {
  for (const el of inerted) el.inert = false;
  inerted = [];
  const top = stack[stack.length - 1];
  if (!top) return;
  for (let el: HTMLElement = top; el.parentElement && el !== document.body; el = el.parentElement) {
    for (const sib of el.parentElement.children) {
      if (sib === el || !(sib instanceof HTMLElement) || sib.inert) continue;
      if (sib.classList.contains("scrim") || sib.matches('[role="status"], [role="alert"], script, style')) continue;
      sib.inert = true;
      inerted.push(sib);
    }
  }
}

/** Svelte action for every modal dialog (Modal, Prompt and the hand-made ones):
 *  - everything outside the dialog becomes `inert` (no clicks, no Tab, hidden from screen readers), except its scrim
 *    and the toast, so focus stays in the dialog;
 *  - focuses the first field (`focusFirst`) and gives focus back to whatever opened it when it closes;
 *  - Escape calls `onescape`, and `onkey` sees other keys (e.g. Enter), only in the topmost dialog. The keys are taken
 *    on the dialog itself, so view-level window shortcuts (Escape in Skins, ContentTab…) don't also fire, and an
 *    m3e menu inside the dialog that handles Escape itself (preventDefault) keeps it. */
export function modalDialog(node: HTMLElement, opts: { onescape?: () => void; onkey?: (e: KeyboardEvent) => void } = {}) {
  let { onescape, onkey } = opts;
  const opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
  stack.push(node);
  applyInert();
  focusFirst(node);

  function handle(e: KeyboardEvent) {
    if (stack[stack.length - 1] !== node || e.defaultPrevented) return;
    if (e.key === "Escape") {
      e.stopPropagation();
      if (onescape) { e.preventDefault(); onescape(); }
    } else onkey?.(e);
  }
  // Focus can end up on <body> (e.g. after the focused button disappears): keys then reach the window only.
  function fallback(e: KeyboardEvent) {
    if (e.target instanceof Node && node.contains(e.target)) return;
    handle(e);
  }
  node.addEventListener("keydown", handle);
  window.addEventListener("keydown", fallback);

  return {
    update(next: { onescape?: () => void; onkey?: (e: KeyboardEvent) => void } = {}) { ({ onescape, onkey } = next); },
    destroy() {
      node.removeEventListener("keydown", handle);
      window.removeEventListener("keydown", fallback);
      const wasTop = stack[stack.length - 1] === node;
      stack.splice(stack.indexOf(node), 1);
      applyInert();
      if (wasTop && opener?.isConnected && !opener.closest("[inert]")) opener.focus({ preventScroll: true });
    },
  };
}
