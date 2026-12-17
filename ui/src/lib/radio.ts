/** Arrow keys in a group of buttons with the role "radio": takes the next one and goes there. */
export function arrows(e: KeyboardEvent, from: number, take: (index: number) => unknown) {
  const by = { ArrowDown: 1, ArrowRight: 1, ArrowUp: -1, ArrowLeft: -1 }[e.key];
  if (!by) return;
  e.preventDefault();
  const all = (e.currentTarget as HTMLElement).parentElement!.children;
  const to = (from + by + all.length) % all.length;
  take(to);
  (all[to] as HTMLElement).focus();
}
