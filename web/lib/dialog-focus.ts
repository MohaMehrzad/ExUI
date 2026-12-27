// Controlled Radix dialogs can open from menus, shortcuts, or another dialog.
// Remember the last control in each layer, since there is no single Dialog.Trigger.
const layers = '[role="dialog"], [role="alertdialog"]';
const lastControl = new WeakMap<Element | Document, HTMLElement>();

export function rememberOpener(node: HTMLElement) {
  lastControl.set(node.closest(layers) ?? document, node);
}

export function trackDialogOpeners() {
  const remember = (event: FocusEvent) => {
    const node = event.target;
    if (!(node instanceof HTMLElement) || node === document.body || node.closest('[role="menu"], [data-radix-focus-guard]')) return;
    rememberOpener(node);
  };
  document.addEventListener("focusin", remember);
  return () => {
    document.removeEventListener("focusin", remember);
    lastControl.delete(document);
  };
}

export function restoreDialogFocus(event: Event) {
  // A new dialog or destination may have already taken focus.
  if (document.activeElement !== document.body) return;
  const top = document.querySelector('[role="dialog"][data-state="open"]:not([aria-hidden]), [role="alertdialog"][data-state="open"]:not([aria-hidden])');
  const opener = lastControl.get(top ?? document);
  if (!opener?.isConnected || opener.matches(":disabled") || !opener.getClientRects().length) return;
  event.preventDefault();
  opener.focus({ preventScroll: true });
}
