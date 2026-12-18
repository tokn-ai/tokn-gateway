// Constrain scrolling to the inspector. Element.scrollIntoView can move
// the outer toolbar in WebKit, and tall panels should show their start.
export function revealDetail(item: HTMLElement) {
  const pane = item.closest(".detail-pane");
  if (!pane) return;
  const box = item.getBoundingClientRect();
  const bounds = pane.getBoundingClientRect();
  const top = bounds.top + parseFloat(getComputedStyle(pane).scrollPaddingTop);
  if (box.bottom > bounds.bottom && box.top > top) {
    pane.scrollTop += Math.min(box.top - top, box.bottom - bounds.bottom + 12);
  }
}
