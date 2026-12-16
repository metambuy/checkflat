<script lang="ts">
  // Plan viewer (D-014): pre-rendered tile pyramid as <img> tiles, pan/zoom by CSS transform, pins
  // as a constant-size overlay. World px = px of the top tile level. The lowest level is always
  // underneath (never blank); the level matching the zoom is chosen when a gesture settles, and
  // only its visible tiles are in the DOM. Stored pins are not draggable (Sprint 4b: a touch that
  // starts on one pans the plan, or selects it if it does not move); only the draft pin is dragged,
  // which is also how a stored pin is moved (move mode, draft.ts).
  import { onMount, tick } from "svelte";
  import { convertFileSrc } from "@tauri-apps/api/core";
  import type { Observation, TileManifest } from "../api";
  import { attachGestures } from "./gestures";
  import { TOP_LEVEL } from "./config";
  import {
    centreOn, chooseLevel, clamp01, clampPan, fitScale, fitTransform, hasArea, insidePlan, maxScale, MIN_ZOOM,
    refit, toNorm, toScreen, type Point, type Size, type Transform,
  } from "./coords";

  let {
    manifest,
    dir,
    pins,
    draft,
    draftLabel = null,
    selectedId = null,
    adding = false,
    ontap,
    onpintap,
    ondraftmove,
    onready,
  }: {
    manifest: TileManifest;
    dir: string;
    pins: Observation[];
    draft: Point | null;
    /** Move mode: the moved pin's marker, shown on the draft instead of "+". */
    draftLabel?: string | null;
    selectedId?: string | null;
    /** Add-pin mode: the next tap on the plan places the draft (crosshair cursor). */
    adding?: boolean;
    ontap: (p: Point) => void;
    onpintap: (id: string) => void;
    ondraftmove: (p: Point) => void;
    /** Once, when the first tiles are decoded and on screen. */
    onready?: () => void;
  } = $props();

  // Resolved pins (green) are drawn first, so the open ones stay on top where they overlap (D-032).
  const ordered = $derived([...pins.filter((p) => p.resolvedAt !== null), ...pins.filter((p) => p.resolvedAt === null)]);

  const DPR = window.devicePixelRatio || 1;
  const DRAG_SLOP = 6;

  let container: HTMLDivElement;
  let view = $state<Size>({ w: 0, h: 0 });
  let t = $state<Transform>({ x: 0, y: 0, scale: 1 });
  let levelIdx = $state(0);
  // Live position of the draft pin while it is being dragged.
  let drag = $state<Point | null>(null);

  // World size: the top level the generator produces, so the transform stays valid while higher
  // levels are still being generated.
  const worldSize = $derived.by((): Size => {
    const long = Math.max(manifest.widthPt, manifest.heightPt);
    return { w: Math.ceil((manifest.widthPt * TOP_LEVEL) / long), h: Math.ceil((manifest.heightPt * TOP_LEVEL) / long) };
  });
  const fit = $derived(view.w ? fitScale(view, worldSize) : 1);
  const maxS = $derived(maxScale(fit, DPR));
  const zoom = $derived(t.scale / fit);

  interface Tile { key: string; src: string; x: number; y: number; w: number; h: number }
  const tiles = $derived.by((): Tile[] => {
    if (!view.w || manifest.levels.length === 0) return [];
    const size = manifest.tile;
    const out: Tile[] = [];
    const push = (idx: number, all: boolean) => {
      const lv = manifest.levels[idx];
      const f = worldSize.w / lv.width; // world px per level px
      let i0 = 0, i1 = lv.cols - 1, j0 = 0, j1 = lv.rows - 1;
      if (!all) {
        const a = toNorm(t, worldSize, 0, 0), b = toNorm(t, worldSize, view.w, view.h);
        i0 = Math.max(0, Math.floor((a.x * lv.width) / size));
        i1 = Math.min(lv.cols - 1, Math.floor((b.x * lv.width) / size));
        j0 = Math.max(0, Math.floor((a.y * lv.height) / size));
        j1 = Math.min(lv.rows - 1, Math.floor((b.y * lv.height) / size));
      }
      for (let j = j0; j <= j1; j++)
        for (let i = i0; i <= i1; i++) {
          const w = Math.min(size, lv.width - i * size), h = Math.min(size, lv.height - j * size);
          out.push({
            key: `${lv.size}/${i}_${j}`,
            src: convertFileSrc(`${dir}/${lv.size}/${i}_${j}.webp`),
            x: i * size * f,
            y: j * size * f,
            w: (w + 0.5) * f, // half a source px of overlap hides seams
            h: (h + 0.5) * f,
          });
        }
    };
    push(0, true);
    const idx = Math.min(levelIdx, manifest.levels.length - 1);
    if (idx > 0) push(idx, false);
    return out;
  });

  function settle() {
    if (manifest.levels.length) levelIdx = chooseLevel(manifest.levels.map((l) => l.size), TOP_LEVEL, t.scale, DPR);
  }

  function setT(nt: Transform) {
    t = clampPan(nt, view, worldSize);
  }

  /** Zoom to `z`× fit around the view centre (or a plan point). */
  export function zoomTo(z: number, at?: Point) {
    const scale = Math.min(Math.max(fit * z, fit * MIN_ZOOM), maxS);
    const c = at ?? toNorm(t, worldSize, view.w / 2, view.h / 2);
    setT(centreOn(view, worldSize, clamp01(c.x), clamp01(c.y), scale));
    settle();
  }

  /** Multiply the zoom around the view centre (keyboard +/−). */
  export function zoomBy(f: number) {
    zoomTo(zoom * f);
  }

  /** Centre a plan point, zooming in to at least 3× fit. */
  export function reveal(p: Point) {
    zoomTo(Math.max(zoom, 3), p);
  }

  export function fitView() {
    setT(fitTransform(view, worldSize));
    settle();
  }

  /** Whether the viewer has a size yet (a 0×0 container is ignored, see onMount). Reads reactive state, so an effect that calls it re-runs when the size arrives. */
  export function hasView(): boolean {
    return hasArea(view);
  }

  const screenOf = (p: Point) => toScreen(t, worldSize, p.x, p.y);
  /** Pin position inside the pins layer (which is translated by t.x, t.y). */
  const offsetOf = (p: Point) => ({ x: p.x * worldSize.w * t.scale, y: p.y * worldSize.h * t.scale });

  /** Pointer handling on the draft pin: movement beyond the slop drags it, saved on release. */
  function pinPointer(e: PointerEvent, start: Point) {
    if (e.pointerType === "mouse" && e.button !== 0) return;
    const el = e.currentTarget as HTMLElement;
    el.setPointerCapture(e.pointerId);
    const r = container.getBoundingClientRect();
    const anchor = screenOf(start);
    const off = { x: e.clientX - r.left - anchor.x, y: e.clientY - r.top - anchor.y }; // no jump under the finger
    const x0 = e.clientX, y0 = e.clientY;
    let dragging = false;
    const move = (m: PointerEvent) => {
      if (m.pointerId !== e.pointerId) return;
      if (!dragging && Math.hypot(m.clientX - x0, m.clientY - y0) < DRAG_SLOP) return;
      dragging = true;
      const n = toNorm(t, worldSize, m.clientX - r.left - off.x, m.clientY - r.top - off.y);
      drag = { x: clamp01(n.x), y: clamp01(n.y) };
    };
    const up = (u: PointerEvent) => {
      if (u.pointerId !== e.pointerId) return;
      el.removeEventListener("pointermove", move);
      el.removeEventListener("pointerup", up);
      el.removeEventListener("pointercancel", up);
      const d = drag;
      drag = null;
      if (dragging && d && u.type === "pointerup") ondraftmove(d);
    };
    el.addEventListener("pointermove", move);
    el.addEventListener("pointerup", up);
    el.addEventListener("pointercancel", up);
  }

  onMount(() => {
    // A 0×0 container (window minimised, layout not settled) is ignored: no transform is computed
    // from it, and the first real size from the ResizeObserver fits the plan.
    const v0 = { w: container.clientWidth, h: container.clientHeight };
    if (hasArea(v0)) {
      view = v0;
      t = fitTransform(view, worldSize);
      settle();
    }
    const ro = new ResizeObserver(() => {
      const nv = { w: container.clientWidth, h: container.clientHeight };
      if (!hasArea(nv) || (nv.w === view.w && nv.h === view.h)) return;
      const old = view;
      view = nv;
      setT(refit(t, old, nv, worldSize));
      settle();
    });
    ro.observe(container);
    void tick().then(() => Promise.all([...container.querySelectorAll("img")].map((i) => i.decode().catch(() => {})))).then(() => onready?.());
    const detach = attachGestures(container, {
      get: () => t,
      set: setT,
      settled: settle,
      minScale: () => fit * MIN_ZOOM,
      maxScale: () => maxS,
      tap: (x, y) => {
        const p = toNorm(t, worldSize, x, y);
        if (insidePlan(p)) ontap(p);
      },
      pintap: (id) => onpintap(id),
    });
    return () => { detach(); ro.disconnect(); };
  });

  // New levels finished while viewing: re-evaluate once they are in the manifest.
  $effect(() => {
    void manifest.levels.length;
    void tick().then(settle);
  });
</script>

<!-- contextmenu is prevented: a still press longer than ~500 ms raises it and Chrome then cancels the pointer (a slow tap on a pin, a slow drag of the draft). -->
<div class="viewer" class:adding bind:this={container} oncontextmenu={(e) => e.preventDefault()} role="presentation">
  <div class="world" style={`width:${worldSize.w}px;height:${worldSize.h}px;transform:translate(${t.x}px,${t.y}px) scale(${t.scale})`}>
    {#each tiles as tl (tl.key)}
      <img src={tl.src} alt="" decoding="async" draggable="false" style={`left:${tl.x}px;top:${tl.y}px;width:${tl.w}px;height:${tl.h}px`} />
    {/each}
  </div>
  <!-- Pins: one layer that moves with the pan (only its translate changes per frame); each pin's
       offset depends on the zoom only. Pins keep their size at every zoom. -->
  <div class="pins" style={`transform:translate(${t.x}px,${t.y}px)`}>
    {#each ordered as pin (pin.id)}
      {@const s = offsetOf({ x: pin.xNorm, y: pin.yNorm })}
      <button
        data-pin={pin.id}
        class="pin"
        class:resolved={pin.resolvedAt !== null}
        class:selected={pin.id === selectedId}
        style={`left:${s.x}px;top:${s.y}px`}
        aria-label={pin.ref}
      ><span class="mark"></span><span class="num" class:long={pin.marker.length > 2}>{pin.marker}</span></button>
    {/each}
    {#if draft}
      {@const s = offsetOf(drag ?? draft)}
      <button data-drag class="pin draft" class:moving={draftLabel !== null} class:dragging={drag !== null} style={`left:${s.x}px;top:${s.y}px`} onpointerdown={(e) => pinPointer(e, draft)} aria-label="draft"><span class="mark"></span><span class="num" class:long={(draftLabel ?? "").length > 2}>{draftLabel ?? "+"}</span></button>
    {/if}
  </div>
  <div class="zoom">{zoom.toFixed(1)}×</div>
</div>

<style>
  .viewer { position: absolute; inset: 0; overflow: hidden; background: #8a8f96; touch-action: none; user-select: none; -webkit-user-select: none; }
  .viewer.adding { cursor: crosshair; }
  .world { position: absolute; left: 0; top: 0; transform-origin: 0 0; background: #fff; }
  .world img { position: absolute; max-width: none; pointer-events: none; }
  /* A pin is a 34 px teardrop whose tip sits on the point; it keeps its size at every zoom. */
  .pins { position: absolute; left: 0; top: 0; width: 0; height: 0; }
  .pin {
    position: absolute; width: 34px; height: 46px; margin: -46px 0 0 -17px; min-height: 0; padding: 0;
    border: none; background: none; touch-action: none; cursor: pointer;
  }
  .pin.draft { cursor: grab; }
  .mark {
    position: absolute; left: 0; top: 0; width: 34px; height: 34px; box-sizing: border-box;
    border-radius: 50% 50% 50% 0; transform: translate(0, 6px) rotate(-45deg); transform-origin: 50% 50%;
    background: #c62828; border: 2px solid #fff; outline: 1px solid rgba(0, 0, 0, 0.35); /* no box-shadow: costly to raster for 50 pins */
  }
  .num { position: absolute; left: 0; top: 6px; width: 34px; line-height: 34px; text-align: center; color: #fff; font-weight: 700; font-size: 13px; }
  /* Per-fraction markers ("PC-01") must still fit the 34 px head. */
  .num.long { font-size: 9px; letter-spacing: -0.3px; }
  .pin.resolved .mark { background: #2e7d32; }
  .pin.selected { z-index: 1; }
  .pin.selected .mark { background: #143c78; outline: 3px solid #ffd54f; }
  .pin.draft .mark { background: #fff; border: 2px dashed #c62828; }
  .pin.draft .num { color: #c62828; font-size: 22px; }
  /* Move mode: the draft is the selected pin, on its way to a new place. */
  .pin.draft.moving .mark { background: #143c78; border: 2px solid #fff; outline: 3px solid #ffd54f; }
  .pin.draft.moving .num { color: #fff; font-size: 13px; }
  .pin.draft.moving .num.long { font-size: 9px; }
  .pin.dragging { cursor: grabbing; z-index: 2; }
  .zoom { position: absolute; right: 8px; top: 8px; color: #fff; background: rgba(0, 0, 0, 0.55); padding: 2px 8px; border-radius: 10px; font-size: 12px; pointer-events: none; }
</style>
