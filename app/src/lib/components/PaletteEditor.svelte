<!--
  Palette editor. Each large bubble is an output color; the small bubbles inside are the source
  colors (tints found in the image) it groups. Gestures:
  - drag a small bubble onto another large one: move that tint to that color;
  - drag a small bubble into empty space: make it a new color (split);
  - drag a large bubble onto another: merge the two colors;
  - click a large bubble: edit its color.
  Keyboard: Enter on a tint picks it, then Enter on a color moves it there (or on "New color").
  Every change becomes `options.paletteEdit`; the engine re-traces with it.

  The bubbles move like marbles (d3-force): the colors push each other apart and settle around the
  center, the tints settle inside their color. A hovered bubble grows; a grabbed one lifts at once and
  follows the pointer; the color a tint is leaving backs away from it, and the color it would join
  grows and opens a gap. With reduced motion, the layout is computed at once and drawn still.
-->
<script lang="ts">
  import { Plus, RotateCcw, X } from '@lucide/svelte';
  import { forceCollide, forceSimulation, type SimulationNodeDatum } from 'd3-force';
  import { onDestroy, untrack } from 'svelte';
  import { Button } from '$lib/components/ui/button';
  import type { Options, Palette, PaletteEdit } from '$lib/engine';
  import { t } from '$lib/i18n';
  import { areaHeight, groupRadius, hit, matchGroups, shadeRadii } from '$lib/palette-layout';

  let { options = $bindable(), palette }: { options: Options; palette: Palette } = $props();

  // --- palette edits ----------------------------------------------------------------------
  let picked = $state<number | null>(null); // keyboard-picked source
  let selected = $state<number | null>(null); // group whose color is being edited

  const groupOf = (source: number) => palette.sources[source]?.group ?? 0;
  const countOf = (g: number) => palette.sources.filter((s) => s.group === g).length;

  /** Black or white, whichever reads better on `hex`. */
  function contrast(hex: string) {
    const c = (i: number) => parseInt(hex.slice(i, i + 2), 16) / 255;
    return 0.2126 * c(1) + 0.7152 * c(3) + 0.0722 * c(5) > 0.55 ? '#000000' : '#ffffff';
  }

  /** Apply a change to the current grouping and hand it to the engine. */
  function edit(change: (groups: number[], colors: (string | null)[]) => void) {
    const groups = palette.sources.map((s) => s.group);
    const colors = palette.groups.map((g) => (g.custom ? g.color : null));
    change(groups, colors);
    options.paletteEdit = { key: palette.key, groups, colors } satisfies PaletteEdit;
    expectPalette();
  }
  /**
   * Moving tints between colors keeps every color as it is: a color is recomputed (the average of its
   * tints) only when the user asks for it ("Use the average color"). So the colors a gesture touches
   * are pinned to their current value.
   */
  function pin(colors: (string | null)[], g: number) {
    colors[g] ??= palette.groups[g]?.color ?? null;
  }
  function moveSource(source: number, to: number) {
    const from = groupOf(source);
    if (from === to) return;
    edit((groups, colors) => {
      groups[source] = to;
      pin(colors, to);
      if (countOf(from) > 1) pin(colors, from);
    });
  }
  function splitSource(source: number) {
    const from = groupOf(source);
    if (countOf(from) < 2) return; // already alone in its color
    edit((groups, colors) => {
      groups[source] = colors.length;
      pin(colors, from);
      colors.push(null); // the new color is the tint's own
    });
  }
  function mergeGroups(from: number, to: number) {
    if (from !== to)
      edit((groups, colors) => {
        groups.forEach((g, i) => g === from && (groups[i] = to));
        pin(colors, to);
      });
    selected = null;
  }
  function setColor(g: number, color: string | null) {
    edit((_, colors) => (colors[g] = color));
  }

  // --- the marbles ------------------------------------------------------------------------
  type GroupNode = SimulationNodeDatum & {
    kind: 'group';
    id: number;
    g: number;
    r: number;
    members: Set<number>;
    gone: boolean;
  };
  type ShadeNode = SimulationNodeDatum & { kind: 'shade'; s: number; r: number; home: number }; // home -1: floating
  type Node = GroupNode | ShadeNode;

  const reduced = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches;
  let area = $state<HTMLDivElement>();
  let width = $state(0);
  let height = $state(144);
  let frame = $state(0); // bumped on every step of the simulation: the template reads the nodes
  let groups: GroupNode[] = [];
  // eslint-disable-next-line svelte/prefer-svelte-reactivity -- mutated by the simulation; `frame` signals the changes
  const shades = new Map<number, ShadeNode>();
  let nextId = 0;
  let paletteKey: Palette['key'] | undefined;

  // Interaction state read by the forces and the template.
  type Drag = { kind: 'group' | 'shade'; node: Node; x: number; y: number; dx: number; dy: number; moved: boolean };
  let drag = $state.raw<Drag | null>(null); // raw: the simulation must see the same node objects
  let pointer = $state({ x: 0, y: 0 }); // in the area's coordinates
  let hover = $state<number | null>(null); // group id under the pointer
  let hoverShade = $state<number | null>(null);
  let target = $state<number | null>(null); // group id the drag would drop into
  let leaving = $state(false); // a dragged tint is outside its color

  const byId = (id: number) => groups.find((n) => n.id === id);

  /** Visual scale of a color bubble: lifted, targeted, hovered, or backing away. */
  function scaleOf(n: GroupNode) {
    if (n.gone) return 0;
    if (drag?.node === n) return 1.08;
    if (target === n.id) return 1.16;
    if (drag?.kind === 'shade' && leaving && (drag.node as ShadeNode).home === n.id) return 0.92;
    if (!drag && hover === n.id) return 1.06;
    return 1;
  }

  const collide = forceCollide<GroupNode>()
    .radius((n) => (n.gone ? 0 : n.r * (hover === n.id && !drag ? 1 : scaleOf(n)) + 5))
    .strength(0.9)
    .iterations(2);

  /** All forces but the colors' collisions: centering, the leaving tint's push, the tints. */
  function forces(alpha: number) {
    const w = width || 300;
    const dragged = drag?.node;
    for (const n of groups) {
      if (n.fx != null || n.gone) continue;
      n.vx! += (w / 2 - n.x!) * 0.04 * alpha;
      n.vy! += (height / 2 - n.y!) * 0.07 * alpha;
      // The color a tint is leaving backs away from it.
      if (dragged?.kind === 'shade' && dragged.home === n.id && leaving) {
        const dx = n.x! - pointer.x;
        const dy = n.y! - pointer.y;
        const d = Math.hypot(dx, dy) || 1;
        const reach = n.r + dragged.r + 18;
        if (d < reach) {
          n.vx! += (dx / d) * (reach - d) * 0.12;
          n.vy! += (dy / d) * (reach - d) * 0.12;
        }
      }
    }
    collide(alpha);
    // Tints: pulled to the center of their color, kept apart, kept inside.
    const list = [...shades.values()];
    for (const s of list) {
      const home = s.home >= 0 ? byId(s.home) : undefined;
      if (s.fx != null || !home) continue;
      s.vx! += (home.x! - s.x!) * 0.3 * alpha;
      s.vy! += (home.y! - s.y!) * 0.3 * alpha;
    }
    for (let i = 0; i < list.length; i++) {
      for (let j = i + 1; j < list.length; j++) {
        const a = list[i]!;
        const b = list[j]!;
        if (a.home !== b.home && dragged !== a && dragged !== b) continue;
        const dx = b.x! + b.vx! - a.x! - a.vx!;
        const dy = b.y! + b.vy! - a.y! - a.vy!;
        const d = Math.hypot(dx, dy) || 0.01;
        const min = a.r + b.r + 2;
        if (d >= min) continue;
        const push = (min - d) / d / 2;
        const af = a.fx != null ? 0 : b.fx != null ? 2 : 1;
        const bf = b.fx != null ? 0 : a.fx != null ? 2 : 1;
        a.vx! -= dx * push * af;
        a.vy! -= dy * push * af;
        b.vx! += dx * push * bf;
        b.vy! += dy * push * bf;
      }
    }
    for (const s of list) {
      if (s.fx != null) continue;
      const home = s.home >= 0 ? byId(s.home) : undefined;
      if (!home) continue;
      const room = Math.max(0, home.r - s.r - 3);
      const dx = s.x! + s.vx! - (home.x! + home.vx!);
      const dy = s.y! + s.vy! - (home.y! + home.vy!);
      const d = Math.hypot(dx, dy);
      if (d > room) {
        s.vx! -= (dx / d) * (d - room);
        s.vy! -= (dy / d) * (d - room);
      }
    }
    // Keep everything in the area.
    for (const n of [...groups, ...list]) {
      if (n.fx != null) continue;
      const nx = n.x! + n.vx!;
      const ny = n.y! + n.vy!;
      if (nx < n.r + 2) n.vx = n.r + 2 - n.x!;
      if (nx > w - n.r - 2) n.vx = w - n.r - 2 - n.x!;
      if (ny < n.r + 2) n.vy = n.r + 2 - n.y!;
      if (ny > height - n.r - 2) n.vy = height - n.r - 2 - n.y!;
    }
  }

  const sim = forceSimulation<Node>([])
    .velocityDecay(0.3)
    .alphaDecay(0.045)
    .force('marbles', forces)
    .on('tick', () => frame++);
  if (reduced) sim.stop();
  onDestroy(() => sim.stop());

  /** Wake the marbles up (or, with reduced motion, settle them at once). */
  function reheat(alpha = 0.35) {
    if (reduced) {
      sim.alpha(1).tick(160);
      frame++;
    } else {
      sim.alpha(Math.max(sim.alpha(), alpha)).restart();
    }
  }

  /** Take a new palette from the engine: keep each bubble's identity and position. */
  function sync(p: Palette) {
    if (p.key !== paletteKey) {
      groups = [];
      shades.clear();
      paletteKey = p.key;
    }
    const w = width || 300;
    const members = p.groups.map((_, g) => p.sources.flatMap((s, i) => (s.group === g ? [i] : [])));
    const ids = matchGroups(groups, members, () => nextId++);
    const old = new Map(groups.map((n) => [n.id, n]));
    const total = p.sources.reduce((n, s) => n + s.pixels, 0) || 1;
    groups = members.map((list, g) => {
      const r = groupRadius(list.reduce((n, i) => n + p.sources[i]!.pixels, 0) / total);
      const prev = old.get(ids[g]!);
      if (prev) return Object.assign(prev, { g, r, members: new Set(list), gone: false });
      const placed = list.map((i) => shades.get(i)).filter((s) => s !== undefined);
      const x = placed.length
        ? placed.reduce((n, s) => n + s.x!, 0) / placed.length
        : w / 2 + (Math.random() - 0.5) * w * 0.6;
      const y = placed.length
        ? placed.reduce((n, s) => n + s.y!, 0) / placed.length
        : height / 2 + (Math.random() - 0.5) * 40;
      return { kind: 'group' as const, id: ids[g]!, g, r, members: new Set(list), gone: false, x, y };
    });
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to this function
    const seen = new Set<number>();
    groups.forEach((n) => {
      const list = members[n.g]!;
      const radii = shadeRadii(
        n.r,
        list.map((i) => p.sources[i]!.pixels),
      );
      list.forEach((i, k) => {
        seen.add(i);
        const s = shades.get(i);
        if (s) Object.assign(s, { r: radii[k]!, home: n.id });
        else {
          const a = Math.random() * Math.PI * 2;
          shades.set(i, {
            kind: 'shade',
            s: i,
            r: radii[k]!,
            home: n.id,
            x: n.x! + Math.cos(a) * n.r * 0.3,
            y: n.y! + Math.sin(a) * n.r * 0.3,
          });
        }
      });
    });
    for (const i of [...shades.keys()]) if (!seen.has(i)) shades.delete(i);
    height = areaHeight(
      w,
      groups.map((n) => n.r),
    );
    sim.nodes([...groups, ...shades.values()]);
    collide.initialize(groups, Math.random);
    reheat(0.6);
    waiting = undefined;
  }

  $effect(() => {
    const p = palette;
    untrack(() => sync(p));
  });
  $effect(() => {
    if (width > 0)
      untrack(
        () => (
          (height = areaHeight(
            width,
            groups.map((n) => n.r),
          )),
          reheat(0.5)
        ),
      );
  });

  // If the engine sends no new palette after an edit (nothing changed), undo the optimistic moves.
  let waiting: ReturnType<typeof setTimeout> | undefined;
  function expectPalette() {
    clearTimeout(waiting);
    const p = palette;
    waiting = setTimeout(() => palette === p && sync(p), 4000);
  }
  onDestroy(() => clearTimeout(waiting));

  // --- pointer gestures -------------------------------------------------------------------
  function local(e: PointerEvent) {
    const rect = area!.getBoundingClientRect();
    return { x: e.clientX - rect.left, y: e.clientY - rect.top };
  }
  function start(e: PointerEvent, node: Node) {
    if (e.button !== 0 || !area) return;
    e.stopPropagation();
    e.preventDefault();
    area.setPointerCapture(e.pointerId);
    const p = local(e);
    pointer = p;
    node.fx = node.x;
    node.fy = node.y;
    drag = { kind: node.kind, node, x: e.clientX, y: e.clientY, dx: p.x - node.x!, dy: p.y - node.y!, moved: false };
    hover = null;
    hoverShade = null;
    reheat(0.3);
    frame++;
  }
  function move(e: PointerEvent) {
    if (!drag || !area) return;
    const p = local(e);
    pointer = p;
    const { node } = drag;
    node.fx = p.x - drag.dx;
    node.fy = p.y - drag.dy;
    node.x = node.fx;
    node.y = node.fy;
    if (!drag.moved && Math.hypot(e.clientX - drag.x, e.clientY - drag.y) > 4) drag = { ...drag, moved: true };
    const others = groups.filter((n) => !n.gone && n !== node);
    const over = hit(
      others.map((n) => ({ n, x: n.x!, y: n.y!, r: n.r * scaleOf(n) })),
      p.x,
      p.y,
    )?.n;
    if (node.kind === 'shade') {
      const home = byId(node.home);
      leaving = !home || Math.hypot(p.x - home.x!, p.y - home.y!) > home.r;
      target = leaving && over && over.id !== node.home ? over.id : null;
    } else {
      target = over?.id ?? null;
    }
    reheat(0.3); // the marbles settle as soon as the pointer rests
    frame++;
  }
  function end(e: PointerEvent) {
    const d = drag;
    if (!d) return;
    drag = null;
    const into = target === null ? undefined : byId(target);
    target = null;
    const wasLeaving = leaving;
    leaving = false;
    d.node.fx = null;
    d.node.fy = null;
    if (!d.moved) {
      // A click: edit the color of the bubble (or of the tint's color).
      const g = d.node.kind === 'group' ? d.node.g : groupOf(d.node.s);
      selected = selected === g ? null : g;
      reheat();
      return;
    }
    const p = local(e);
    const inArea = p.x >= 0 && p.y >= 0 && p.x <= (width || 0) && p.y <= height;
    if (d.node.kind === 'shade') {
      const s = d.node;
      const home = byId(s.home);
      if (into && into.id !== s.home) {
        // Optimistic: the tint rolls into its new color while the engine re-traces.
        home?.members.delete(s.s);
        into.members.add(s.s);
        s.home = into.id;
        moveSource(s.s, into.g);
      } else if (wasLeaving && inArea && home && home.members.size > 1) {
        home.members.delete(s.s);
        s.home = -1;
        splitSource(s.s);
      }
    } else if (into) {
      const from = d.node;
      for (const s of shades.values()) if (s.home === from.id) s.home = into.id;
      for (const i of from.members) into.members.add(i);
      from.members.clear();
      from.gone = true;
      mergeGroups(from.g, into.g);
    }
    reheat(0.5);
  }
  function cancel() {
    if (!drag) return;
    drag.node.fx = null;
    drag.node.fy = null;
    drag = null;
    target = null;
    leaving = false;
    reheat();
  }
  // Hovering only lights the bubble up: moving the others would move the target under the pointer.
  function enter(id: number) {
    if (!drag) hover = id;
  }
  function leave(id: number) {
    if (hover === id) hover = null;
  }

  // --- keyboard ---------------------------------------------------------------------------
  function keySource(e: KeyboardEvent, i: number) {
    if (e.key === 'Enter' || e.key === ' ') {
      e.preventDefault();
      e.stopPropagation();
      picked = picked === i ? null : i;
    }
  }
  function keyGroup(e: KeyboardEvent, g: number) {
    if (e.key !== 'Enter' && e.key !== ' ') return;
    e.preventDefault();
    if (picked !== null) {
      moveSource(picked, g);
      picked = null;
    } else {
      selected = selected === g ? null : g;
    }
  }
  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      cancel();
      picked = null;
      selected = null;
    }
  }

  // --- what the template draws -------------------------------------------------------------
  type ShadeView = { s: number; x: number; y: number; r: number };
  const view = $derived.by(() => {
    void frame;
    const dragged = drag?.node;
    // eslint-disable-next-line svelte/prefer-svelte-reactivity -- local to this derivation
    const inside = new Map<number, ShadeView[]>();
    const free: ShadeView[] = [];
    for (const s of shades.values()) {
      const v = { s: s.s, x: s.x!, y: s.y!, r: s.r };
      if (s === dragged || s.home < 0) free.push(v);
      else inside.set(s.home, [...(inside.get(s.home) ?? []), v]);
    }
    return {
      groups: groups.map((n) => ({
        id: n.id,
        g: n.g,
        x: n.x!,
        y: n.y!,
        r: n.r,
        scale: scaleOf(n),
        shades: inside.get(n.id) ?? [],
      })),
      free,
    };
  });
  const selectedGroup = $derived(selected === null ? undefined : palette.groups[selected]);
  const draggedShade = $derived(drag?.kind === 'shade' ? (drag.node as ShadeNode).s : null);
  const newColorHint = $derived(
    drag?.kind === 'shade' &&
      drag.moved &&
      leaving &&
      target === null &&
      (byId((drag.node as ShadeNode).home)?.members.size ?? 0) > 1,
  );
  const ease = 'cubic-bezier(0.2, 0.9, 0.3, 1.25)';
</script>

<svelte:window onpointermove={move} onpointerup={end} onpointercancel={cancel} onkeydown={onKeydown} />

<div class="flex flex-col gap-2">
  <div
    bind:this={area}
    bind:clientWidth={width}
    data-palette-area
    role="group"
    aria-label={t('colors.area')}
    class={[
      'relative touch-none overflow-hidden rounded-lg border transition-colors select-none',
      drag?.kind === 'shade' && drag.moved ? 'border-dashed border-primary bg-primary/5' : 'bg-muted/40',
    ]}
    style:height="{height}px"
  >
    {#each view.groups as n (n.id)}
      {@const group = palette.groups[n.g]}
      {#if group}
        {@const ring = contrast(group.color)}
        {@const lifted = drag?.node.kind === 'group' && (drag.node as GroupNode).id === n.id}
        <div
          class="absolute top-0 left-0"
          style:transform="translate({n.x - n.r}px, {n.y - n.r}px)"
          style:z-index={lifted ? 30 : target === n.id ? 20 : hover === n.id ? 10 : 1}
        >
          <div
            data-group={n.g}
            role="button"
            tabindex="0"
            aria-label={t('colors.color', { color: group.color, count: countOf(n.g) })}
            aria-pressed={selected === n.g}
            class={[
              'relative cursor-grab rounded-full outline-offset-2 focus-visible:outline-2 focus-visible:outline-ring',
              selected === n.g && 'outline-2 outline-ring',
              lifted && 'cursor-grabbing',
            ]}
            style:width="{2 * n.r}px"
            style:height="{2 * n.r}px"
            style:background-color={group.color}
            style:scale={n.scale}
            style:box-shadow={lifted
              ? '0 14px 28px -8px rgb(0 0 0 / 0.45)'
              : target === n.id
                ? `0 0 0 3px ${ring}55, 0 10px 22px -10px rgb(0 0 0 / 0.4)`
                : hover === n.id
                  ? '0 8px 18px -8px rgb(0 0 0 / 0.4)'
                  : '0 1px 3px rgb(0 0 0 / 0.18)'}
            style:transition="scale 220ms {ease}, box-shadow 200ms ease-out"
            onpointerdown={(e) =>
              start(
                e,
                groups.find((g) => g.id === n.id)!,
              )}
            onpointerenter={() => enter(n.id)}
            onpointerleave={() => leave(n.id)}
            onkeydown={(e) => keyGroup(e, n.g)}
          >
            {#each n.shades as s (s.s)}
              <button
                type="button"
                class={[
                  'absolute cursor-grab rounded-full border-2 outline-offset-1 focus-visible:outline-2 focus-visible:outline-ring',
                  picked === s.s && 'outline-2 outline-ring',
                ]}
                style:left="{n.r + s.x - n.x - s.r}px"
                style:top="{n.r + s.y - n.y - s.r}px"
                style:width="{2 * s.r}px"
                style:height="{2 * s.r}px"
                style:background-color={palette.sources[s.s]?.color}
                style:border-color={ring}
                style:scale={hoverShade === s.s && !drag ? 1.25 : 1}
                style:box-shadow={hoverShade === s.s && !drag ? '0 4px 10px -3px rgb(0 0 0 / 0.5)' : 'none'}
                style:transition="scale 180ms {ease}, box-shadow 180ms ease-out"
                aria-label={t('colors.shade', { color: palette.sources[s.s]?.color ?? '' })}
                aria-pressed={picked === s.s}
                onpointerdown={(e) => start(e, shades.get(s.s)!)}
                onpointerenter={() => !drag && (hoverShade = s.s)}
                onpointerleave={() => hoverShade === s.s && (hoverShade = null)}
                onkeydown={(e) => keySource(e, s.s)}
              ></button>
            {/each}
          </div>
        </div>
      {/if}
    {/each}

    {#if newColorHint}
      {@const s = shades.get(draggedShade!)}
      {#if s}
        <div
          class="pointer-events-none absolute top-0 left-0 rounded-full border-2 border-dashed border-primary"
          style:width="{2 * (s.r + 10)}px"
          style:height="{2 * (s.r + 10)}px"
          style:transform="translate({s.x! - s.r - 10}px, {s.y! - s.r - 10}px)"
        ></div>
      {/if}
    {/if}

    {#each view.free as s (s.s)}
      {@const lifted = draggedShade === s.s}
      <button
        type="button"
        tabindex="-1"
        class={[
          'absolute top-0 left-0 rounded-full border-2 border-white',
          lifted ? 'z-40 cursor-grabbing' : 'z-5 cursor-grab',
        ]}
        style:width="{2 * s.r}px"
        style:height="{2 * s.r}px"
        style:transform="translate({s.x - s.r}px, {s.y - s.r}px) scale({lifted ? 1.2 : 1})"
        style:background-color={palette.sources[s.s]?.color}
        style:box-shadow={lifted ? '0 10px 20px -6px rgb(0 0 0 / 0.5)' : '0 1px 3px rgb(0 0 0 / 0.2)'}
        aria-label={t('colors.shade', { color: palette.sources[s.s]?.color ?? '' })}
        onpointerdown={(e) => start(e, shades.get(s.s)!)}
      ></button>
    {/each}
  </div>

  {#if picked !== null}
    <Button variant="outline" size="sm" class="self-center" onclick={() => (splitSource(picked!), (picked = null))}>
      <Plus />
      {t('colors.newColor')}
    </Button>
  {/if}

  {#if selectedGroup && selected !== null}
    {@const group = selectedGroup}
    <div class="flex items-center gap-2 rounded-lg border p-2">
      <label class="flex flex-1 items-center gap-2 text-sm">
        <input
          type="color"
          class="size-8 cursor-pointer rounded border bg-transparent"
          value={group.color}
          onchange={(e) => setColor(selected!, (e.currentTarget as HTMLInputElement).value)}
        />
        <span class="font-mono text-xs">{group.color}</span>
      </label>
      {#if group.custom}
        <Button variant="ghost" size="sm" onclick={() => setColor(selected!, null)}>
          <RotateCcw />
          {t('colors.revert')}
        </Button>
      {/if}
      <Button variant="ghost" size="icon-sm" aria-label={t('common.close')} onclick={() => (selected = null)}>
        <X />
      </Button>
    </div>
  {/if}

  <p class="text-xs text-muted-foreground">{t('colors.help')}</p>
</div>
