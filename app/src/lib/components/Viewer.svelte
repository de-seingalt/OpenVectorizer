<script lang="ts">
  // Zoomable / pannable comparison of the original raster and the SVG result.
  // The stage is laid out at its zoomed size (not CSS-scaled) so the SVG is
  // re-rendered crisply by the browser at every zoom level.
  import { Loader2, Maximize, Minus, Plus, ScanSearch } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { NOT_KEPT_COLOR, sharpnessColor, UNMEASURED_COLOR, type Overlay } from '$lib/analysis';
  import type { CornerInfo, Guide, GridFit, GuideItem, GuideSet, Script } from '$lib/engine';
  import { GUIDE_COLORS, ITEM_COLORS } from '$lib/guides';

  /** A rectangle in image pixels. */
  export type Rect = { x: number; y: number; w: number; h: number };
  import { percent, t } from '$lib/i18n';
  import { svgParts } from '$lib/svg';
  import { LENS, prefs } from '$lib/prefs.svelte';

  type Mode = 'compare' | 'original' | 'vector';

  let {
    rasterUrl,
    svg,
    width,
    height,
    corners = [],
    showCorners = false,
    selectedCorner = $bindable(null),
    onToggleCorner,
    onSetCornerRadius,
    guides = [],
    showGuides = false,
    onToggleGuide,
    interactive = true,
    inspection = null,
    busy = null,
  }: {
    rasterUrl: string;
    /** The SVG document of the result (drawn inline, as vectors, at screen resolution). */
    svg: string | null;
    width: number;
    height: number;
    /** Corner markers drawn over the preview when `showCorners` is on. */
    corners?: CornerInfo[];
    showCorners?: boolean;
    selectedCorner?: CornerInfo | null;
    /** Double-click on a marker. */
    onToggleCorner?: (corner: CornerInfo) => void;
    /** Radius set by dragging the selected corner's arc (0 = sharp). */
    onSetCornerRadius?: (corner: CornerInfo, radius: number) => void;
    /** Guides drawn over the preview when `showGuides` is on; a click turns one off or on. */
    guides?: Guide[];
    showGuides?: boolean;
    onToggleGuide?: (guide: Guide) => void;
    /**
     * Corners and guides can be picked on the preview (the Retouch mode, docs/UI.md §9);
     * otherwise they are drawn for display only.
     */
    interactive?: boolean;
    /**
     * Analysis tab (docs/UI.md, step 1): a map of the analysis takes the place of the result
     * (none: the original alone), drawn with `opacity`; `dim` darkens the original under it.
     */
    inspection?: {
      overlay: Overlay | null;
      /**
       * Guides of the Guide detection tab drawn as vectors: those of `script` (all of its own,
       * those under its minimum relevance faint and dashed), or with no script the relevant ones
       * of every script; `min` is the minimum relevance per script, `hidden` the kinds not drawn.
       */
      guides?: {
        set: GuideSet;
        script: Script | null;
        min: readonly number[];
        hidden?: Partial<Record<string, boolean>>;
        selected: GuideItem | null;
        onSelect: (g: GuideItem | null) => void;
      } | null;
      /** A pixel-art grid drawn over the image (px of the image). */
      grid?: GridFit | null;
      /** Drawing a rectangle around one pixel-art cell; `rect` is the last one drawn. */
      square?: { active: boolean; rect: Rect | null; onDraw: (r: Rect) => void } | null;
      opacity: number;
      dim: boolean;
    } | null;
    /**
     * What is being computed, shown over the view (already delayed by the caller so that fast
     * updates don't flicker); the result or map on screen is then the previous one, drawn faded.
     */
    busy?: string | null;
  } = $props();

  const inspecting = $derived(inspection !== null);
  const overlay = $derived(inspection?.overlay ?? null);
  const guideView = $derived(inspection?.guides ?? null);
  const SCRIPT_INDEX: Record<Script, number> = { edges: 0, shapes: 1, strokes: 2, grid: 3 };
  /** The guides drawn, with whether each is under its script's minimum relevance. */
  const shownGuides = $derived.by(() => {
    const v = guideView;
    if (!v) return [];
    return v.set.guides
      .filter((g) => v.hidden?.[g.kind] !== true && (v.script === null || g.script === v.script))
      .map((g) => ({ g, dropped: g.relevance < (v.min[SCRIPT_INDEX[g.script]] ?? 0) }))
      .filter((x) => v.script !== null || !x.dropped)
      .reverse();
  });
  const sameGuide = (a: GuideItem, b: GuideItem | null | undefined) =>
    b != null && a.kind === b.kind && a.x === b.x && a.y === b.y && a.length === b.length;
  const shapes = $derived(guideView);
  /** The Edges section colors its edges by their sharpness (σ_b). */
  const sharpness = $derived(guideView?.script === 'edges');
  /** Lines of the pixel-art grid, inside the image. */
  const gridLines = $derived.by(() => {
    const g = inspection?.grid;
    if (!g) return { xs: [] as number[], ys: [] as number[] };
    const line = (offset: number, cell: number, first: number, n: number, size: number) =>
      Array.from({ length: n + 1 }, (_, i) => offset + (first + i) * cell).filter((v) => v >= 0 && v <= size);
    return {
      xs: line(g.spec.offsetX, g.spec.cellWidth, g.firstColumn, g.columns, width),
      ys: line(g.spec.offsetY, g.spec.cellHeight, g.firstRow, g.rows, height),
    };
  });
  let drawing = $state<{ x0: number; y0: number; rect: Rect } | null>(null);
  /** Whether there is something to compare the original with. */
  const second = $derived(inspecting ? overlay !== null : svg !== null);
  /** The result or map on screen is out of date: a newer one is being computed. */
  const stale = $derived(busy !== null && second);
  const STALE_FILTER = 'grayscale(0.8) opacity(0.5)';
  let overlayCanvas = $state<HTMLCanvasElement>();
  $effect(() => {
    const o = overlay;
    const c = overlayCanvas;
    if (!o || !c) return;
    c.width = o.image.width;
    c.height = o.image.height;
    c.getContext('2d')?.putImageData(o.image, 0, 0);
  });

  const guideColor = GUIDE_COLORS;

  /** Path of a corner drawn as its two sides near the apex, joined by its arc when rounded. */
  function cornerShape(k: CornerInfo, r: number) {
    const [ix, iy] = k.din;
    const [ox, oy] = k.dout;
    const turn = Math.acos(Math.max(-1, Math.min(1, ix * ox + iy * oy)));
    const half = Math.max(1e-3, (Math.PI - turn) / 2);
    const round = r > 0.05;
    const t = round ? r / Math.tan(half) : 0;
    const t1 = { x: k.x - ix * t, y: k.y - iy * t };
    const t2 = { x: k.x + ox * t, y: k.y + oy * t };
    const leg = 14 / scale;
    const sweep = ix * oy - iy * ox > 0 ? 1 : 0;
    const f = (v: number) => Math.round(v * 100) / 100;
    const d =
      `M${f(t1.x - ix * leg)} ${f(t1.y - iy * leg)}L${f(t1.x)} ${f(t1.y)}` +
      (round ? `A${f(r)} ${f(r)} 0 0 ${sweep} ${f(t2.x)} ${f(t2.y)}` : '') +
      `L${f(t2.x + ox * leg)} ${f(t2.y + oy * leg)}`;
    // Middle of the arc, on the bisector, at r·(1/sin(half) − 1) from the apex.
    const bx = ox - ix;
    const by = oy - iy;
    const bl = Math.hypot(bx, by) || 1;
    const m = r * (1 / Math.sin(half) - 1);
    return {
      d,
      round,
      r,
      half,
      bis: { x: bx / bl, y: by / bl },
      handle: { x: k.x + (bx / bl) * m, y: k.y + (by / bl) * m },
    };
  }

  // Radius drag on the selected corner: previewed while dragging, applied on release.
  let dragging = $state<{ k: CornerInfo; r: number } | null>(null);
  function radiusAt(e: PointerEvent, k: CornerInfo) {
    const rect = box!.getBoundingClientRect();
    const p = { x: (e.clientX - rect.left - tx) / scale, y: (e.clientY - rect.top - ty) / scale };
    const g = cornerShape(k, 0);
    const m = Math.max(0, (p.x - k.x) * g.bis.x + (p.y - k.y) * g.bis.y);
    return Math.min(k.maxRadius, m / Math.max(1e-6, 1 / Math.sin(g.half) - 1));
  }
  function startRadiusDrag(e: PointerEvent, k: CornerInfo) {
    if (e.button !== 0) return;
    e.stopPropagation();
    dragging = { k, r: k.sharp ? 0 : k.radius };
  }
  function moveRadiusDrag(e: PointerEvent) {
    if (dragging) dragging = { ...dragging, r: radiusAt(e, dragging.k) };
  }
  function endRadiusDrag() {
    if (dragging) onSetCornerRadius?.(dragging.k, dragging.r);
    dragging = null;
  }

  // Content of the result document, without its own <svg> element, and the view box its
  // coordinates are in (smaller than the image when the engine traced a reduced copy of it).
  const parts = $derived(svg ? svgParts(svg) : { viewBox: null, inner: '' });

  const isSelected = (k: CornerInfo) => selectedCorner !== null && k.x === selectedCorner.x && k.y === selectedCorner.y;
  const inGroup = (k: CornerInfo) => selectedCorner?.group != null && k.group === selectedCorner.group;

  let mode = $state<Mode>('compare');
  let split = $state(0.5);
  let scale = $state(1);
  let tx = $state(0);
  let ty = $state(0);
  let box: HTMLDivElement | undefined = $state();
  let boxW = $state(0);
  let boxH = $state(0);

  const MIN = 0.05;
  const MAX = 64;
  const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));

  function fit() {
    if (!boxW || !boxH) return;
    // Only writes `scale`: the refit effect below must not depend on it, or every zoom
    // would trigger a refit that cancels it.
    const s = clamp(Math.min((boxW - 48) / width, (boxH - 96) / height), MIN, 8);
    scale = s;
    tx = (boxW - width * s) / 2;
    ty = (boxH - 40 - height * s) / 2;
  }

  function zoomAt(factor: number, mx = boxW / 2, my = boxH / 2) {
    const next = clamp(scale * factor, MIN, MAX);
    tx = mx - (mx - tx) * (next / scale);
    ty = my - (my - ty) * (next / scale);
    scale = next;
  }

  // Refit whenever a new image (size) arrives or the viewport size is first known.
  $effect(() => {
    void width;
    void height;
    if (boxW && boxH) fit();
  });

  function onWheel(e: WheelEvent) {
    e.preventDefault();
    const r = box!.getBoundingClientRect();
    zoomAt(Math.exp(-e.deltaY * 0.0015), e.clientX - r.left, e.clientY - r.top);
  }

  let drag: { kind: 'pan' | 'split'; x: number; y: number } | null = null;

  /** Image pixel under the pointer. */
  function imagePoint(e: PointerEvent): [number, number] {
    const r = box!.getBoundingClientRect();
    return [clamp((e.clientX - r.left - tx) / scale, 0, width), clamp((e.clientY - r.top - ty) / scale, 0, height)];
  }

  function onPointerDown(e: PointerEvent, kind: 'pan' | 'split') {
    if (e.button !== 0) return;
    e.stopPropagation();
    if (kind === 'pan' && lensActive && e.pointerType === 'touch') {
      lensTouch = true;
      trackLens(e);
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      return;
    }
    if (kind === 'pan' && inspection?.square?.active) {
      const [x, y] = imagePoint(e);
      drawing = { x0: x, y0: y, rect: { x, y, w: 0, h: 0 } };
      (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
      return;
    }
    drag = { kind, x: e.clientX, y: e.clientY };
    (e.currentTarget as HTMLElement).setPointerCapture(e.pointerId);
  }

  function onPointerMove(e: PointerEvent) {
    if (lensActive && (e.pointerType !== 'touch' || lensTouch)) trackLens(e);
    if (lensTouch) return;
    if (drawing) {
      const [x, y] = imagePoint(e);
      const d = drawing;
      drawing = {
        ...d,
        rect: { x: Math.min(x, d.x0), y: Math.min(y, d.y0), w: Math.abs(x - d.x0), h: Math.abs(y - d.y0) },
      };
      return;
    }
    if (!drag) return;
    if (drag.kind === 'pan') {
      tx += e.clientX - drag.x;
      ty += e.clientY - drag.y;
    } else {
      const r = box!.getBoundingClientRect();
      split = clamp((e.clientX - r.left - tx) / (width * scale), 0, 1);
    }
    drag = { ...drag, x: e.clientX, y: e.clientY };
  }

  function endDrag(e?: PointerEvent) {
    if (lensTouch || e?.pointerType === 'touch') {
      lensTouch = false;
      trackLens(null);
    }
    drag = null;
    const d = drawing;
    drawing = null;
    // A click (no rectangle) does nothing.
    if (d && d.rect.w >= 1 && d.rect.h >= 1) inspection?.square?.onDraw(d.rect);
  }
  const shownRect = $derived(drawing?.rect ?? inspection?.square?.rect ?? null);

  // --- Inspect lens (docs/UI.md §8, item 11) -------------------------------------------------
  // In the Original and Result modes, a circular window around the pointer shows the other
  // image, aligned pixel for pixel, at a constant size on screen.
  let inspectOn = $state(false);
  /** The lens is available: one image is shown alone and there is another to look through to. */
  const lensMode = $derived(mode !== 'compare' && second);
  const lensActive = $derived(inspectOn && lensMode);
  /** Pointer position in the viewport (px), or `null` when off the image. */
  let lensAt = $state<{ x: number; y: number } | null>(null);
  let lensFrame = 0;
  let lensNext: { x: number; y: number } | null = null;
  /** Follows the pointer, once per frame. */
  function trackLens(e: PointerEvent | null) {
    if (e && box) {
      const r = box.getBoundingClientRect();
      const x = e.clientX - r.left;
      const y = e.clientY - r.top;
      const inside = x >= tx && y >= ty && x <= tx + width * scale && y <= ty + height * scale;
      lensNext = inside ? { x, y } : null;
    } else lensNext = null;
    if (!lensFrame)
      lensFrame = requestAnimationFrame(() => {
        lensFrame = 0;
        lensAt = lensNext;
      });
  }
  const lensRadius = $derived(prefs.lensSize / 2);
  /** The lens as a clip path, in the coordinates of the stage (the image box) or of the viewport. */
  const lensClip = (dx: number, dy: number) =>
    lensAt ? `circle(${lensRadius}px at ${lensAt.x - dx}px ${lensAt.y - dy}px)` : 'circle(0px at 0 0)';
  /** Touch: the lens shows while pressing and dragging (the pan is suspended). */
  let lensTouch = false;

  function isTyping(target: EventTarget | null) {
    const el = target as HTMLElement | null;
    return !!el && (el.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(el.tagName));
  }
  function onLensKey(e: KeyboardEvent) {
    if (e.ctrlKey || e.metaKey || e.altKey || isTyping(e.target)) return;
    if (e.key === 'i' || e.key === 'I') {
      if (!lensMode) return;
      inspectOn = !inspectOn;
    } else if (e.key === 'Escape') {
      inspectOn = false;
    } else if (lensActive && (e.key === '[' || e.key === ']')) {
      prefs.lensSize = prefs.lensSize + (e.key === ']' ? LENS.step : -LENS.step);
    }
  }
  const pixelated = $derived(scale >= 2);
</script>

<!-- Corner radius drag: followed anywhere on the page until the button is released. -->
<svelte:window
  onpointermove={moveRadiusDrag}
  onpointerup={endRadiusDrag}
  onpointercancel={() => (dragging = null)}
  onkeydown={onLensKey}
/>

<div
  bind:this={box}
  bind:clientWidth={boxW}
  bind:clientHeight={boxH}
  class="checker relative h-full w-full touch-none overflow-hidden select-none {inspection?.square?.active
    ? 'cursor-crosshair'
    : 'cursor-grab active:cursor-grabbing'}"
  onwheel={onWheel}
  onpointerdown={(e) => onPointerDown(e, 'pan')}
  onpointermove={onPointerMove}
  onpointerup={endDrag}
  onpointercancel={endDrag}
  onpointerleave={() => trackLens(null)}
  role="application"
  aria-label={t('viewer.preview')}
  aria-busy={busy !== null}
>
  <div
    class="absolute shadow-lg"
    style:left="{tx}px"
    style:top="{ty}px"
    style:width="{width * scale}px"
    style:height="{height * scale}px"
  >
    {#if mode !== 'vector' || !second}
      <img
        src={rasterUrl}
        alt={t('viewer.original')}
        draggable="false"
        class="absolute inset-0 h-full w-full"
        style:image-rendering={pixelated ? 'pixelated' : 'auto'}
        style:filter={inspection?.dim && (overlay || shapes) ? 'brightness(0.45) grayscale(0.7)' : 'none'}
      />
    {/if}
    {#if overlay && (mode !== 'original' || lensActive)}
      <div
        class="pointer-events-none absolute inset-0 overflow-hidden"
        style:clip-path={mode === 'compare'
          ? `inset(0 0 0 ${width * scale * split}px)`
          : mode === 'original'
            ? lensClip(tx, ty)
            : 'none'}
        role="img"
        aria-label={overlay.label}
        data-layer={overlay.kind}
      >
        <canvas
          bind:this={overlayCanvas}
          class="absolute top-0 left-0"
          aria-hidden="true"
          style:width="{overlay.cover[0] * 100}%"
          style:height="{overlay.cover[1] * 100}%"
          style:opacity={inspection?.opacity ?? 1}
          style:filter={stale ? STALE_FILTER : 'none'}
          style:image-rendering={overlay.tiles || pixelated ? 'pixelated' : 'auto'}
        ></canvas>
      </div>
    {/if}
    {#if guideView && mode !== 'original'}
      <!-- Guides of the Guide detection tab, in the pixels of their image, stretched over the
           image; the most relevant drawn last (on top). -->
      <svg
        class="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        viewBox="0 0 {guideView.set.imageWidth} {guideView.set.imageHeight}"
        preserveAspectRatio="none"
        role="group"
        aria-label={t('det.markers')}
        data-guides={shownGuides.length}
        data-script={guideView.script ?? 'overview'}
        style:opacity={inspection?.opacity ?? 1}
        style:filter={stale ? STALE_FILTER : 'none'}
      >
        {#each shownGuides as { g, dropped }, i (i)}
          {@const sel = sameGuide(g, guideView.selected)}
          <g
            class="pointer-events-auto cursor-pointer outline-none"
            role="button"
            tabindex={shownGuides.length <= 300 ? 0 : -1}
            aria-label={t('det.item', {
              kind: t(`det.kind.${g.kind}`),
              relevance: Math.round(g.relevance * 100),
              x: Math.round(g.x),
              y: Math.round(g.y),
            })}
            aria-pressed={sel}
            data-guide={g.kind}
            data-dropped={dropped}
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => guideView.onSelect(sel ? null : g)}
            onkeydown={(e) => {
              if (e.key === 'Enter' || e.key === ' ') {
                e.preventDefault();
                guideView.onSelect(sel ? null : g);
              }
            }}
          >
            <path d={g.d} fill="none" stroke="transparent" stroke-width="10" vector-effect="non-scaling-stroke" />
            {#if sharpness && !dropped}
              <!-- A dark casing, so that the light and dark ends of the scale read on any image. -->
              <path
                d={g.d}
                fill="none"
                stroke="#000"
                stroke-opacity="0.55"
                stroke-width={sel ? 6 : 3.75}
                stroke-linecap="round"
                vector-effect="non-scaling-stroke"
              />
            {/if}
            <path
              d={g.d}
              fill="none"
              data-sharpness={sharpness && !dropped ? (g.blur == null ? 'none' : 'measured') : undefined}
              stroke={dropped
                ? NOT_KEPT_COLOR
                : sharpness
                  ? g.blur == null
                    ? UNMEASURED_COLOR
                    : sharpnessColor(g.blur)
                  : ITEM_COLORS[g.kind]}
              stroke-opacity={dropped ? 0.8 : 1}
              stroke-width={sel ? 4 : dropped ? 1.25 : 1.75}
              stroke-dasharray={dropped ? '3 3' : 'none'}
              stroke-linecap="round"
              vector-effect="non-scaling-stroke"
            />
          </g>
        {/each}
      </svg>
    {/if}
    {#if (gridLines.xs.length || gridLines.ys.length) && mode !== 'original'}
      <svg
        class="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        viewBox="0 0 {width} {height}"
        preserveAspectRatio="none"
        role="img"
        aria-label={t('pre.pixelArt.gridLabel')}
        data-grid="{gridLines.xs.length}x{gridLines.ys.length}"
      >
        {#each gridLines.xs as x, i (i)}
          <line
            x1={x}
            y1="0"
            x2={x}
            y2={height}
            stroke="#f43f5e"
            stroke-opacity="0.7"
            stroke-width="1"
            vector-effect="non-scaling-stroke"
          />
        {/each}
        {#each gridLines.ys as y, i (i)}
          <line
            x1="0"
            y1={y}
            x2={width}
            y2={y}
            stroke="#f43f5e"
            stroke-opacity="0.7"
            stroke-width="1"
            vector-effect="non-scaling-stroke"
          />
        {/each}
      </svg>
    {/if}
    {#if shownRect}
      <svg
        class="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        viewBox="0 0 {width} {height}"
        preserveAspectRatio="none"
        aria-hidden="true"
        data-square
      >
        <rect
          x={shownRect.x}
          y={shownRect.y}
          width={shownRect.w}
          height={shownRect.h}
          fill="#38bdf8"
          fill-opacity="0.15"
          stroke="#0284c7"
          stroke-width="2"
          stroke-dasharray="4 3"
          vector-effect="non-scaling-stroke"
        />
      </svg>
    {/if}
    {#if svg && !inspecting && (mode !== 'original' || lensActive)}
      <!-- The result is drawn inline, covering the viewport only, with a viewBox on the visible
           part of the image: the browser draws the curves at screen resolution at any zoom (an
           <img> would be rasterized once, and blurred when enlarged). -->
      <svg
        class="pointer-events-none absolute transition-[filter] duration-200"
        style:left="{-tx}px"
        style:top="{-ty}px"
        width={boxW}
        height={boxH}
        viewBox="{-tx / scale} {-ty / scale} {boxW / scale} {boxH / scale}"
        preserveAspectRatio="none"
        role="img"
        aria-label={stale ? t('viewer.vectorStale') : t('viewer.vector')}
        data-stale={stale}
        style:clip-path={mode === 'compare'
          ? `inset(0 0 0 ${Math.max(0, tx + width * scale * split)}px)`
          : mode === 'original'
            ? lensClip(0, 0)
            : 'none'}
        style:filter={stale ? STALE_FILTER : 'none'}
      >
        <!-- The document's own view box, stretched over the image (0 0 width height). -->
        <svg
          x="0"
          y="0"
          {width}
          {height}
          viewBox={parts.viewBox ?? `0 0 ${width} ${height}`}
          preserveAspectRatio="none"
          data-result
        >
          <!-- eslint-disable-next-line svelte/no-at-html-tags -- engine output: paths with fill colors only -->
          {@html parts.inner}
        </svg>
      </svg>
    {/if}
    {#if lensActive && mode === 'vector'}
      <!-- The original through the lens, over the result (or the map). -->
      <img
        src={rasterUrl}
        alt=""
        draggable="false"
        class="pointer-events-none absolute inset-0 h-full w-full"
        style:image-rendering={pixelated ? 'pixelated' : 'auto'}
        style:clip-path={lensClip(tx, ty)}
        data-lens-image
      />
    {/if}
    {#if showGuides && svg && !inspecting}
      <svg
        class="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        viewBox="0 0 {width} {height}"
        role="group"
        aria-label={t('guides.markers')}
      >
        {#each guides as g, i (i)}
          <g
            class="outline-none {interactive ? 'pointer-events-auto cursor-pointer' : 'pointer-events-none'}"
            role="button"
            aria-disabled={!interactive}
            tabindex={interactive && guides.length <= 300 ? 0 : -1}
            aria-label={t('guides.marker', {
              kind: t(`guides.kind.${g.kind}`),
              status: t(`guides.status.${g.status}`),
              x: Math.round(g.x),
              y: Math.round(g.y),
            })}
            aria-pressed={interactive ? g.status === 'followed' || g.status === 'forced' : undefined}
            data-status={g.status}
            data-guide={i}
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => {
              if (interactive) onToggleGuide?.(g);
            }}
            onkeydown={(e) => {
              if (interactive && (e.key === 'Enter' || e.key === ' ')) {
                e.preventDefault();
                onToggleGuide?.(g);
              }
            }}
          >
            <!-- Wide invisible stroke: easier to click. -->
            <path d={g.d} fill="none" stroke="transparent" stroke-width="10" vector-effect="non-scaling-stroke" />
            <path
              d={g.d}
              fill="none"
              stroke={g.status === 'off' ? '#9ca3af' : guideColor[g.kind]}
              stroke-width={g.status === 'forced' ? 2.5 : g.status === 'followed' ? 1.5 : 1.25}
              stroke-opacity={g.status === 'candidate' ? 0.6 : 1}
              stroke-dasharray={g.status === 'followed' || g.status === 'forced'
                ? g.kind === 'symmetry'
                  ? `${6 / scale} ${3 / scale}`
                  : 'none'
                : `${2 / scale} ${3 / scale}`}
              vector-effect="non-scaling-stroke"
            />
          </g>
        {/each}
      </svg>
    {/if}
    {#if showCorners && svg && !inspecting}
      <svg
        class="pointer-events-none absolute inset-0 h-full w-full overflow-visible"
        viewBox="0 0 {width} {height}"
        role="group"
        aria-label={t('corners.markers')}
      >
        {#each corners as k, i (i)}
          {@const sel = isSelected(k)}
          {@const g = cornerShape(k, dragging && isSelected(dragging.k) && sel ? dragging.r : k.sharp ? 0 : k.radius)}
          {@const color = k.edited ? '#2563eb' : g.round ? '#d97706' : '#16a34a'}
          <g
            class="outline-none {interactive ? 'pointer-events-auto cursor-pointer' : 'pointer-events-none'}"
            role="button"
            aria-disabled={!interactive}
            tabindex={interactive && corners.length <= 300 ? 0 : -1}
            aria-label={t('corners.marker', {
              state: k.sharp ? t('corners.sharp') : t('corners.rounded'),
              x: Math.round(k.x),
              y: Math.round(k.y),
            })}
            aria-pressed={interactive ? sel : undefined}
            data-corner={i}
            onpointerdown={(e) => e.stopPropagation()}
            onclick={() => {
              if (interactive) selectedCorner = sel ? null : k;
            }}
            ondblclick={() => {
              if (interactive) onToggleCorner?.(k);
            }}
            onkeydown={(e) => {
              if (!interactive) return;
              if (e.key === 'Enter') selectedCorner = sel ? null : k;
              else if (e.key === ' ') {
                e.preventDefault();
                onToggleCorner?.(k);
              }
            }}
          >
            <!-- Wide invisible stroke: easier to click. -->
            <path d={g.d} fill="none" stroke="transparent" stroke-width="12" vector-effect="non-scaling-stroke" />
            <path
              d={g.d}
              fill="none"
              stroke={color}
              stroke-width={sel ? 3 : inGroup(k) ? 2.25 : 1.75}
              stroke-linejoin="round"
              vector-effect="non-scaling-stroke"
            />
          </g>
          {#if sel && interactive}
            <!-- Drag along the bisector to set the radius (to the apex: sharp). -->
            <circle
              class="pointer-events-auto cursor-move"
              role="slider"
              tabindex="-1"
              aria-label={t('corners.cornerRadius')}
              aria-valuemin={0}
              aria-valuemax={Math.round(k.maxRadius * 10) / 10}
              aria-valuenow={Math.round(g.r * 10) / 10}
              data-corner-handle
              cx={g.handle.x}
              cy={g.handle.y}
              r={5 / scale}
              fill="white"
              stroke={color}
              stroke-width={2 / scale}
              onpointerdown={(e) => startRadiusDrag(e, k)}
            />
          {/if}
        {/each}
      </svg>
    {/if}
  </div>

  {#if lensActive && lensAt}
    <div
      class="pointer-events-none absolute z-10 rounded-full border border-white/80 shadow-[0_0_0_1px_rgb(0_0_0/0.35)]"
      style:left="{lensAt.x - lensRadius}px"
      style:top="{lensAt.y - lensRadius}px"
      style:width="{prefs.lensSize}px"
      style:height="{prefs.lensSize}px"
      data-lens={mode === 'vector' ? 'original' : 'result'}
      aria-hidden="true"
    ></div>
  {/if}

  {#if second && mode === 'compare'}
    <!-- Split handle -->
    <div
      class="absolute top-0 bottom-0 z-10 w-6 -translate-x-1/2 cursor-ew-resize"
      style:left="{tx + width * scale * split}px"
      onpointerdown={(e) => onPointerDown(e, 'split')}
      role="slider"
      aria-label={t('viewer.compare')}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(split * 100)}
      tabindex="0"
      onkeydown={(e) => {
        if (e.key === 'ArrowLeft') split = clamp(split - 0.05, 0, 1);
        if (e.key === 'ArrowRight') split = clamp(split + 0.05, 0, 1);
      }}
    >
      <div class="mx-auto h-full w-0.5 bg-primary shadow"></div>
      <div
        class="absolute top-1/2 left-1/2 flex size-7 -translate-1/2 items-center justify-center rounded-full bg-primary text-xs text-primary-foreground shadow-md"
      >
        ⇆
      </div>
    </div>
    <span class="absolute top-3 left-3 rounded bg-background/80 px-2 py-0.5 text-xs">{t('viewer.original')}</span>
    <span class="absolute top-3 right-3 rounded bg-background/80 px-2 py-0.5 text-xs">
      {overlay ? overlay.label : t('viewer.vector')}
    </span>
  {/if}

  {#if busy !== null}
    <!-- Busy: an indeterminate bar along the top, and what is computed. The status bar and the
         panels carry the live region; this is the visible cue. -->
    <div
      class="pointer-events-none absolute inset-x-0 top-0 z-20 h-0.5 overflow-hidden bg-primary/20"
      aria-hidden="true"
    >
      <div class="busy-bar h-full w-1/3 bg-primary"></div>
    </div>
    <div
      class="pointer-events-none absolute top-3 left-1/2 z-20 flex -translate-x-1/2 items-center gap-2 rounded-full border bg-background/90 px-3 py-1 text-xs shadow-sm backdrop-blur"
      data-busy
    >
      <Loader2 class="size-3.5 animate-spin text-primary" aria-hidden="true" />
      <span class="font-medium">{busy}</span>
      {#if stale}
        <span class="text-muted-foreground" data-stale-label>· {t('viewer.previousResult')}</span>
      {/if}
    </div>
  {/if}

  <!-- Toolbar -->
  <div
    class="absolute bottom-3 left-1/2 flex -translate-x-1/2 items-center gap-2 rounded-lg border bg-background/90 p-1 shadow-sm backdrop-blur"
    onpointerdown={(e) => e.stopPropagation()}
    role="toolbar"
    tabindex="-1"
  >
    <ToggleGroup.Root
      type="single"
      size="sm"
      value={mode}
      onValueChange={(v) => {
        if (v) mode = v as Mode;
      }}
    >
      <ToggleGroup.Item value="compare">{t('viewer.compare')}</ToggleGroup.Item>
      <ToggleGroup.Item value="original">{t('viewer.original')}</ToggleGroup.Item>
      <ToggleGroup.Item value="vector" disabled={!second}>
        {inspecting ? t('viewer.layer') : t('viewer.vector')}
      </ToggleGroup.Item>
    </ToggleGroup.Root>
    {#if lensMode}
      <Button
        variant={inspectOn ? 'secondary' : 'ghost'}
        size="icon-sm"
        aria-label={t('viewer.inspect')}
        title={t('viewer.inspect')}
        aria-pressed={inspectOn}
        onclick={() => (inspectOn = !inspectOn)}
        data-inspect
      >
        <ScanSearch />
      </Button>
    {/if}
    <div class="h-5 w-px bg-border"></div>
    <Button variant="ghost" size="icon-sm" aria-label={t('viewer.zoomOut')} onclick={() => zoomAt(1 / 1.25)}>
      <Minus />
    </Button>
    <span class="w-12 text-center text-xs tabular-nums">{percent(scale)}</span>
    <Button variant="ghost" size="icon-sm" aria-label={t('viewer.zoomIn')} onclick={() => zoomAt(1.25)}>
      <Plus />
    </Button>
    <Button variant="ghost" size="icon-sm" aria-label={t('viewer.fit')} title={t('viewer.fit')} onclick={fit}>
      <Maximize />
    </Button>
  </div>
</div>

<style>
  .busy-bar {
    animation: busy-slide 1.2s ease-in-out infinite;
  }
  @keyframes busy-slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(300%);
    }
  }
  @media (prefers-reduced-motion: reduce) {
    .busy-bar {
      width: 100%;
      animation: none;
      opacity: 0.6;
    }
  }
  .checker {
    background-color: var(--muted);
    background-image:
      linear-gradient(45deg, var(--border) 25%, transparent 25%),
      linear-gradient(-45deg, var(--border) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--border) 75%),
      linear-gradient(-45deg, transparent 75%, var(--border) 75%);
    background-size: 20px 20px;
    background-position:
      0 0,
      0 10px,
      10px -10px,
      -10px 0;
  }
</style>
