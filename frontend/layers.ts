// A departing page can still be painted while its replacement receives focus.
export function deactivate(el: Element) {
  if (
    document.activeElement instanceof HTMLElement &&
    el.contains(document.activeElement)
  )
    document.activeElement.blur();
  (el as HTMLElement).inert = true;
  el.setAttribute("aria-hidden", "true");
}
export function activate(el: Element) {
  (el as HTMLElement).inert = false;
  el.removeAttribute("aria-hidden");
}
