// Tooltips for the benchmarks' dot plots. Each row ships its tooltip
// prerendered and hidden (`.tip-src`); this shows a copy next to the mark
// under the pointer (on a tap, the nearest one), highlights that tool, and
// keeps it inside the chart and the window. Hover, focus (arrow keys move
// between marks) or tap; tap elsewhere or Esc hides it. Without JS the rows
// keep their aria-labels.

const MARGIN = 8;

export function benchTooltips() {
  const tracks = [...document.querySelectorAll<HTMLElement>("[data-tip-track]")];
  if (!tracks.length) return;

  const tip = document.createElement("div");
  tip.className = "bench-tip";
  tip.id = "bench-tip";
  tip.setAttribute("role", "tooltip");
  tip.hidden = true;
  document.body.append(tip);

  let track: HTMLElement | null = null;
  let dot: HTMLElement | null = null;

  const dots = (t: HTMLElement) =>
    [...t.querySelectorAll<HTMLElement>(".dot")].sort(
      (a, b) => a.getBoundingClientRect().left - b.getBoundingClientRect().left,
    );

  const nearest = (t: HTMLElement, x: number, y: number) => {
    let best: HTMLElement | null = null;
    let d = Number.POSITIVE_INFINITY;
    for (const el of t.querySelectorAll<HTMLElement>(".dot")) {
      const r = el.getBoundingClientRect();
      const dd = (r.left + r.width / 2 - x) ** 2 + (r.top + r.height / 2 - y) ** 2;
      if (dd < d) {
        d = dd;
        best = el;
      }
    }
    return best;
  };

  const place = () => {
    if (!track) return;
    const a = (dot ?? track).getBoundingClientRect();
    const box = (track.closest("figure") ?? track).getBoundingClientRect();
    const left = Math.max(box.left, 0) + MARGIN;
    const right = Math.min(box.right, window.innerWidth) - MARGIN;
    tip.style.maxWidth = `${Math.max(right - left, 160)}px`;
    const w = tip.offsetWidth;
    const h = tip.offsetHeight;
    const x = Math.min(Math.max(a.left + a.width / 2 - w / 2, left), right - w);
    // Above the mark when it fits on screen, else below.
    const y = a.top - h - MARGIN >= MARGIN ? a.top - h - MARGIN : a.bottom + MARGIN;
    tip.style.left = `${Math.round(x)}px`;
    tip.style.top = `${Math.round(Math.min(y, window.innerHeight - h - MARGIN))}px`;
  };

  const show = (t: HTMLElement, d: HTMLElement | null) => {
    if (track !== t) {
      hide();
      tip.innerHTML = t.querySelector(".tip-src")?.innerHTML ?? "";
      track = t;
      t.setAttribute("aria-describedby", tip.id);
    }
    dot = d;
    const id = d?.dataset.id;
    for (const li of tip.querySelectorAll<HTMLElement>(".tip-row"))
      li.classList.toggle("on", li.dataset.id === id);
    for (const el of t.querySelectorAll<HTMLElement>(".dot")) el.classList.toggle("on", el === d);
    tip.hidden = false;
    place();
  };

  function hide() {
    if (!track) return;
    for (const el of track.querySelectorAll<HTMLElement>(".dot.on")) el.classList.remove("on");
    track.removeAttribute("aria-describedby");
    track = null;
    dot = null;
    tip.hidden = true;
  }

  for (const t of tracks) {
    t.addEventListener("pointermove", (e) => {
      if (e.pointerType === "touch") return;
      // Only over a mark (its few pixels of padding included); the top-most
      // one under the pointer wins. Empty chart space shows nothing.
      const d = (e.target as Element).closest<HTMLElement>(".dot");
      if (!d) return hide();
      if (track !== t || d !== dot) show(t, d);
    });
    t.addEventListener("pointerleave", (e) => {
      if (e.pointerType !== "touch") hide();
    });
    t.addEventListener("focus", () => {
      // Keyboard focus only; a mouse click focuses the row too.
      if (track !== t && t.matches(":focus-visible"))
        show(t, t.querySelector<HTMLElement>(".dot-clove") ?? dots(t)[0] ?? null);
    });
    t.addEventListener("blur", () => {
      if (track === t) hide();
    });
    t.addEventListener("keydown", (e) => {
      if (e.key === "Escape") return hide();
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      e.preventDefault();
      const all = dots(t);
      const i = dot ? all.indexOf(dot) : -1;
      const next =
        all[Math.min(Math.max(i + (e.key === "ArrowRight" ? 1 : -1), 0), all.length - 1)];
      show(t, next ?? null);
    });
  }

  // Taps: on a row, the nearest mark; anywhere else, hide. Mouse clicks are
  // left to the hover handling above.
  document.addEventListener("click", (e) => {
    if ((e as PointerEvent).pointerType === "mouse") return;
    const t = (e.target as Element | null)?.closest<HTMLElement>("[data-tip-track]");
    if (t) show(t, nearest(t, e.clientX, e.clientY));
    else hide();
  });
  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape") hide();
  });
  let queued = false;
  const follow = () => {
    if (tip.hidden || queued) return;
    queued = true;
    requestAnimationFrame(() => {
      queued = false;
      place();
    });
  };
  window.addEventListener("scroll", follow, { passive: true });
  window.addEventListener("resize", follow);
  // The platform switch hides the row that's showing.
  for (const r of document.querySelectorAll(".os-radio")) r.addEventListener("change", hide);
}
