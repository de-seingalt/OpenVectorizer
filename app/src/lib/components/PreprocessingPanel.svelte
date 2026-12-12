<script lang="ts">
  // Pre-processing and Guide detection tabs (docs/UI.md §3.1–3.2): the filters (or scripts) of
  // the step in pipeline order, each with its switch (or why it cannot be turned off), its
  // results, its settings and its view. Guide detection opens on its overview: the retained
  // guides of every script over the processed image.
  import { ChevronDown, ChevronRight, Eye, EyeOff, Loader2 } from '@lucide/svelte';
  import AutoReset from '$lib/components/AutoReset.svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { CLASS_COLORS, HEAT_GRADIENT, heatValue } from '$lib/analysis';
  import {
    AUTO_VALUES,
    DEFAULT_OPTIONS,
    DEFAULT_ZONE_SETTINGS,
    MAX_CELLS_RANGE,
    autoRounding,
    driven,
    type GridFit,
    type GuideItem,
    type GuideSet,
    type LayerResult,
    type Options,
    type ReportResult,
    type ZoneSettings,
  } from '$lib/engine';
  import {
    FILTERS,
    SCRIPTS,
    SHAPE_KINDS,
    factorToSlider,
    isManual,
    isOn,
    resetFilter,
    setOn,
    sliderToFactor,
    type FilterId,
    type ShapeKind,
    type Tab,
    type View,
  } from '$lib/filters';
  import { GUIDE_COLORS } from '$lib/guides';
  import type { Rect } from '$lib/components/Viewer.svelte';
  import { decimal, percent, t } from '$lib/i18n';

  let {
    tab,
    options = $bindable(),
    report = null,
    selected = $bindable(null),
    view = $bindable('original'),
    opacity = $bindable(1),
    dim = $bindable(false),
    layerResult = null,
    guideSet = null,
    minRelevance = $bindable(),
    hiddenKinds = $bindable(),
    selectedGuide = $bindable(null),
    zoneSettings = $bindable(),
    drawingSquare = $bindable(false),
    square = null,
    onKeepSquare,
    loading = false,
    error = null,
  }: {
    tab: Tab;
    options: Options;
    report?: ReportResult | null;
    /** The filter selected; on Guide detection, `null` is the overview. */
    selected?: FilterId | null;
    view?: View;
    opacity?: number;
    dim?: boolean;
    /** The map shown (its description and cost), when the view is a map. */
    layerResult?: Omit<LayerResult, 'data'> | null;
    /** The guides of the Guide detection step, with their relevance. */
    guideSet?: GuideSet | null;
    /** Minimum relevance shown per script (`SCRIPTS` order); `null`: automatic. */
    minRelevance: (number | null)[];
    /** Kinds of base shapes not drawn over the image. */
    hiddenKinds: Partial<Record<ShapeKind, boolean>>;
    selectedGuide?: GuideItem | null;
    zoneSettings: ZoneSettings;
    /** The pixel-art grid tool: drawing a rectangle around one cell. */
    drawingSquare?: boolean;
    /** The last rectangle drawn and the grid snapped from it. */
    square?: { rect: Rect; fit: GridFit | null } | null;
    /** Use the rectangle as drawn as the grid. */
    onKeepSquare?: () => void;
    /** A map or the summary is being computed (shown after a short delay by the caller). */
    loading?: boolean;
    error?: string | null;
  } = $props();

  // (Absent values arrive as `undefined` from the engine, `null` in the generated types.)
  const r = $derived(report?.report ?? null);
  const info = $derived(layerResult && layerResult.info.kind === view ? layerResult.info : null);
  const pre = $derived(options.preprocessing);
  const det = $derived(options.detection);
  const mb = (bytes: number) => decimal(bytes / (1024 * 1024), 1);
  /** A value with a sensible number of decimals. */
  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  const factor = (v: number) => `×${decimal(v, 2)}`;
  /** The results on screen are the previous ones while newer ones are computed. */
  const stale = $derived(loading && r !== null);
  const reduced = $derived(r !== null && (r.width !== r.sourceWidth || r.height !== r.sourceHeight));
  /** JPEG as measured, before any override. */
  const jpegMeasured = $derived(
    r !== null && r.jpegScore >= r.jpegScoreThreshold && r.jpegSignificance >= r.jpegSignificanceThreshold,
  );

  /** Stages of step 1 (raster analysis, clean-up, detections), then the others of the session. */
  const stepOne = (stage: string) => /^(analysis|edges|detect|denoise)/.test(stage);
  const timings = $derived(r?.timings ?? []);
  const stepOneTotal = $derived(
    timings.filter((x) => stepOne(x.stage) && !x.stage.includes(':')).reduce((s, x) => s + x.ms, 0),
  );
  const total = $derived(timings.filter((x) => !x.stage.includes(':')).reduce((s, x) => s + x.ms, 0));
  const stepOneTimings = $derived(
    timings
      .filter((x) => stepOne(x.stage) && !x.stage.includes(':'))
      .flatMap((x) => [x, ...timings.filter((y) => y.stage.startsWith(`${x.stage}:`))]),
  );
  const channelNames = ['R', 'G', 'B'];
  const range = (sigmas: number[], floor: number) => {
    const v = sigmas.map((s) => Math.max(s, floor));
    return `${decimal(Math.min(...v), 2)}–${decimal(Math.max(...v), 2)}`;
  };

  const kindCount = (k: ShapeKind) => r?.shapes.find((c) => c.kind === k);
  const shapesKept = $derived(r?.shapes.filter((c) => c.kind !== 'junction').reduce((s, c) => s + c.kept, 0) ?? 0);
  const shapesDetected = $derived(
    r?.shapes.filter((c) => c.kind !== 'junction').reduce((s, c) => s + c.detected, 0) ?? 0,
  );

  /** The image is traced as pixel art (its own pipeline: the other detections are skipped). */
  const pixel = $derived(r?.pixelArt ?? null);
  /** The values that the Detail slider gives the settings left on automatic. */
  const autoDenoise = $derived(driven(options.detail).denoise);
  const rounding = $derived(options.rounding ?? autoRounding(options.detail));
  const filters = $derived(FILTERS.filter((f) => f.tab === tab && (!f.pixelArtOnly || pixel !== null)));

  function select(id: FilterId) {
    if (selected === id) {
      // Guide detection: a second click goes back to the overview.
      if (tab === 'detection') {
        selected = null;
        view = 'guides';
      }
      return;
    }
    selected = id;
    view = FILTERS.find((f) => f.id === id)!.views[0]!;
  }

  function overview() {
    selected = null;
    view = 'guides';
  }

  /** Index of a script in `minRelevance`, and its minimum relevance in force. */
  const autoMin = (i: number) => guideSet?.autoMinRelevance[i] ?? 0;
  const minOf = (i: number) => minRelevance[i] ?? autoMin(i);
  function setMin(i: number, v: number | null) {
    const next = [...minRelevance];
    next[i] = v;
    minRelevance = next;
  }
  /** Guides of a script: retained (at or above its minimum relevance) / all. */
  function retained(script: (typeof SCRIPTS)[number]) {
    const i = SCRIPTS.indexOf(script);
    const all = guideSet?.guides.filter((g) => g.script === script) ?? [];
    return { kept: all.filter((g) => g.relevance >= minOf(i)).length, all: all.length };
  }
  const relevanceText = (v: number) => percent(v);
  const tenth = (v: number) => Math.round(v * 10) / 10;

  // Keep the selected filter in sight (also when the tab opens on it).
  let list = $state<HTMLOListElement>();
  $effect(() => {
    const id = selected;
    const card = list?.querySelector(`[data-filter="${id}"]`);
    if (card && 'scrollIntoView' in card) requestAnimationFrame(() => card.scrollIntoView({ block: 'nearest' }));
  });

  /** One-line result shown in the filter's header. */
  function headline(id: FilterId): string {
    if (!r) return '';
    switch (id) {
      case 'input': {
        const tags = [
          r.jpeg ? t('pre.input.jpeg') : null,
          r.small ? t('pre.input.small') : null,
          r.transparent ? t('pre.input.transparent') : null,
        ].filter((x) => x !== null);
        return tags.length ? tags.join(' · ') : t('pre.input.plain');
      }
      case 'downscale':
        return reduced ? `${r.sourceWidth}×${r.sourceHeight} → ${r.width}×${r.height}` : t('pre.downscale.none');
      case 'pixelArt':
        if (pre.pixelArt === 'off') return t('pre.off');
        return pixel
          ? t('pre.pixelArt.headline', {
              cell: decimal(pixel.grid.spec.cellWidth, 1),
              colors: pixel.colors,
              quality: percent(pixel.grid.quality),
            })
          : t('pre.pixelArt.none');
      case 'grid':
        return pixel ? t('det.grid.headline', { columns: pixel.grid.columns, rows: pixel.grid.rows }) : '';
      case 'noise':
        return t('pre.noise.headline', {
          value: decimal(r.noise.channels.reduce((s, c) => s + c.mean, 0) / Math.max(1, r.noise.channels.length), 2),
        });
      case 'cleanup':
        return isOn(options, 'cleanup')
          ? t('pre.cleanup.headline', { strength: percent(r.cleanup.strength), changed: percent(r.cleanup.changed) })
          : t('pre.off');
      case 'edges':
        return t('pre.edges.headline', { points: int(r.edges.points), chains: int(r.edges.chains) });
      case 'thresholds':
        if (!det.edges.localThresholds) return t('pre.off');
        return r.jpeg
          ? t('pre.thresholds.headline', { tiles: int(r.edges.raisedTiles) })
          : t('pre.thresholds.inactive');
      case 'strokes':
        return det.strokes
          ? t('pre.strokes.headline', { strokes: int(r.edges.ridges), spots: int(r.edges.blobs) })
          : t('pre.off');
      case 'shapes':
        return det.shapes.enabled
          ? t('pre.shapes.headline', { kept: int(shapesKept), detected: int(shapesDetected) })
          : t('pre.off');
      case 'busy':
        return t('pre.busy.headline', { tiles: int(r.busy.busyTiles), total: int(r.busy.tiles) });
      case 'zones':
        return t('pre.zones.headline');
    }
  }

  function setKind(k: ShapeKind, on: boolean) {
    options.detection.shapes = {
      ...det.shapes,
      kinds: { ...det.shapes.kinds, [k]: on },
    };
  }

  const FACTORS = ['scale', 'contrast', 'significance', 'persistence', 'isolation'] as const;
</script>

{#snippet row(label: string, value: string, hint: string = '')}
  <dt class="text-muted-foreground" title={hint || undefined}>{label}</dt>
  <dd class="text-right tabular-nums">{value}</dd>
{/snippet}

{#snippet factorSlider(id: string, label: string, value: number | null, auto: number, set: (v: number | null) => void)}
  <div class="flex flex-col gap-2">
    <div class="flex items-center justify-between gap-2">
      <Label for={id}>{label}</Label>
      <span class="flex items-center gap-1.5">
        <span class="text-xs text-muted-foreground tabular-nums">{factor(value ?? auto)}</span>
        <AutoReset manual={value !== null} value={factor(auto)} setting={label} onReset={() => set(null)} />
      </span>
    </div>
    <Slider
      {id}
      {label}
      type="single"
      min={-2}
      max={2}
      step={0.25}
      value={factorToSlider(value ?? auto)}
      onValueChange={(v) => {
        const f = sliderToFactor(v);
        if (f !== (value ?? auto)) set(f);
      }}
    />
  </div>
{/snippet}

{#snippet legend()}
  {#if info && info.encoding === 'heat'}
    {#if info.counts[0] === 0}
      <p class="text-xs">{t('pre.legend.empty')}</p>
    {:else}
      <div class="flex flex-col gap-1" data-legend="heat">
        <div class="h-2.5 rounded-sm" style:background={HEAT_GRADIENT} aria-hidden="true"></div>
        <div class="flex justify-between text-xs text-muted-foreground tabular-nums">
          <span>{num(heatValue(info, 1))}</span>
          {#if info.log}<span>{num(heatValue(info, 128))}</span>{/if}
          <span>
            {info.kind === 'noise' || info.kind === 'edges' || info.kind === 'blur' ? '≥ ' : ''}{num(
              heatValue(info, 255),
            )}
          </span>
        </div>
        <p class="text-xs text-muted-foreground">{t(`pre.unit.${info.kind}` as 'pre.unit.noise')}</p>
      </div>
    {/if}
  {:else if info && info.encoding === 'classes'}
    <ul class="flex flex-col gap-1 text-xs" data-legend="classes">
      {#each CLASS_COLORS[info.kind] ?? [] as color, i (color)}
        <li class="flex items-center gap-2">
          <span class="size-2.5 shrink-0 rounded-full" style:background={color} aria-hidden="true"></span>
          <span class="flex-1">{t(`pre.class.${info.kind}.${i}` as 'pre.class.status.0')}</span>
          <span class="text-muted-foreground tabular-nums">{int(info.counts[i] ?? 0)}</span>
        </li>
      {/each}
    </ul>
  {:else if info && info.kind === 'zones'}
    <p class="text-xs" data-legend="zones">{t('pre.zones.count', { count: info.counts[0] ?? 0 })}</p>
    <ul class="flex flex-col gap-1 text-xs">
      {#each info.legend.slice(0, 12) as entry, i (i)}
        <li class="flex items-center gap-2">
          <span class="size-2.5 shrink-0 rounded-sm" style:background="rgb({entry.color.join(' ')})" aria-hidden="true"
          ></span>
          <span class="flex-1">
            {typeof entry.hue === 'number'
              ? t('pre.zones.hue', { hue: Math.round(entry.hue) })
              : t('pre.zones.neutral')}
          </span>
          <span class="text-muted-foreground tabular-nums">
            {t('pre.zones.family', { share: percent(entry.share), count: entry.zones })}
          </span>
        </li>
      {/each}
    </ul>
    {#if info.legend.length > 12}
      <p class="text-xs text-muted-foreground">{t('pre.zones.more', { count: info.legend.length - 12 })}</p>
    {/if}
  {/if}
  {#if layerResult && info}
    <p class="text-xs text-muted-foreground tabular-nums">
      {t('pre.cost', {
        ms: Math.round(layerResult.ms),
        width: info.width,
        height: info.height,
        memory: mb(layerResult.memory),
      })}
    </p>
  {/if}
{/snippet}

{#snippet viewControls(views: readonly View[])}
  <div class="flex flex-col gap-2 rounded-lg bg-muted/40 p-2" id="layer-legend" aria-live="polite">
    {#if views.length > 1}
      <ToggleGroup.Root
        type="single"
        size="sm"
        variant="outline"
        class="w-full"
        aria-label={t('pre.view')}
        value={view}
        onValueChange={(v) => {
          if (v) view = v as View;
        }}
      >
        {#each views as v (v)}
          <ToggleGroup.Item value={v} class="flex-1 text-xs">{t(`pre.views.${v}.label`)}</ToggleGroup.Item>
        {/each}
      </ToggleGroup.Root>
    {/if}
    <p class="text-xs text-muted-foreground">
      {t(`pre.views.${view}.hint`, { gain: info?.gain ?? 8, global: info ? num(info.min) : '1' })}
    </p>
    {@render legend()}
    {#if error}
      <p class="text-xs text-destructive" role="alert">{error}</p>
    {/if}
    {#if view !== 'original'}
      <div class="flex items-center gap-3">
        <Label for="layer-opacity" class="shrink-0 text-xs font-normal">{t('pre.opacity')}</Label>
        <Slider
          id="layer-opacity"
          label={t('pre.opacity')}
          type="single"
          min={0}
          max={1}
          step={0.05}
          bind:value={opacity}
        />
        <span class="w-9 text-right text-xs text-muted-foreground tabular-nums">{percent(opacity)}</span>
      </div>
      <div class="flex items-center justify-between gap-3">
        <Label for="layer-dim" class="text-xs font-normal">{t('pre.dim')}</Label>
        <Switch id="layer-dim" bind:checked={dim} />
      </div>
    {/if}
  </div>
{/snippet}

{#snippet relevanceSlider(script: (typeof SCRIPTS)[number])}
  {@const i = SCRIPTS.indexOf(script)}
  {@const n = retained(script)}
  <div class="flex flex-col gap-2" data-relevance={script}>
    <div class="flex items-center justify-between gap-2">
      <Label for="min-relevance-{script}">{t('det.minRelevance')}</Label>
      <span class="flex items-center gap-1.5">
        <span class="text-xs text-muted-foreground tabular-nums">{relevanceText(minOf(i))}</span>
        <AutoReset
          manual={minRelevance[i] !== null}
          value={relevanceText(autoMin(i))}
          setting={t('det.minRelevance')}
          onReset={() => setMin(i, null)}
        />
      </span>
    </div>
    <Slider
      id="min-relevance-{script}"
      label={t('det.minRelevance')}
      type="single"
      min={0}
      max={1}
      step={0.05}
      value={minOf(i)}
      onValueChange={(v) => {
        if (v !== minOf(i)) setMin(i, v);
      }}
    />
    <p class="text-xs text-muted-foreground tabular-nums">
      {t('det.retained', { kept: int(n.kept), all: int(n.all) })}
      {#if guideSet && guideSet.omitted[i]! > 0}· {t('det.omitted', { count: int(guideSet.omitted[i]!) })}{/if}
    </p>
  </div>
{/snippet}

{#snippet inputSettings(
  id: string,
  image: 'original' | 'preprocessed',
  blur: number,
  defaults: { image: string; blur: number },
  set: (image: 'original' | 'preprocessed', blur: number) => void,
)}
  <div class="flex flex-col gap-2 rounded-md border p-2" data-input={id}>
    <div class="flex items-center justify-between gap-2">
      <span id="{id}-image-label" class="text-xs font-medium">{t('det.input.image')}</span>
      <AutoReset
        manual={image !== defaults.image || blur !== defaults.blur}
        value={t(`det.input.${defaults.image as 'original'}`)}
        setting={t('det.input.title')}
        onReset={() => set(defaults.image as 'original', defaults.blur)}
      />
    </div>
    <ToggleGroup.Root
      type="single"
      variant="outline"
      size="sm"
      class="w-full"
      aria-labelledby="{id}-image-label"
      value={image}
      onValueChange={(v) => {
        if (v) set(v as 'original', blur);
      }}
    >
      <ToggleGroup.Item value="original" class="flex-1 text-xs">{t('det.input.original')}</ToggleGroup.Item>
      <ToggleGroup.Item value="preprocessed" class="flex-1 text-xs">{t('det.input.preprocessed')}</ToggleGroup.Item>
    </ToggleGroup.Root>
    <div class="flex items-center gap-3">
      <Label for="{id}-blur" class="shrink-0 text-xs font-normal">{t('det.input.blur')}</Label>
      <Slider
        id="{id}-blur"
        label={t('det.input.blur')}
        type="single"
        min={0}
        max={4}
        step={0.25}
        value={blur}
        onValueChange={(v) => {
          if (v !== blur) set(image, v);
        }}
      />
      <span class="w-12 text-right text-xs text-muted-foreground tabular-nums">{decimal(blur, 2)} px</span>
    </div>
  </div>
{/snippet}

{#snippet guideDetails()}
  {#if selectedGuide}
    {@const g = selectedGuide}
    <div class="flex flex-col gap-1 rounded-md border p-2 text-xs" aria-live="polite" data-selected-guide={g.kind}>
      <p class="font-medium">
        {t(`det.kind.${g.kind}`)} · {t('det.relevance', { value: relevanceText(g.relevance) })}
        {#if g.relevance < minOf(SCRIPTS.indexOf(g.script))}
          <Badge variant="outline" class="ml-1">{t('det.dropped')}</Badge>
        {/if}
      </p>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
        {#each FACTORS as k (k)}
          {@render row(t(`det.factor.${k}`), percent(g.factors[k]), t(`det.factorHint.${k}`))}
        {/each}
        {@render row(t('det.length'), `${decimal(g.length, 1)} px`)}
        {#if g.significance > 0}{@render row(t('det.significance'), decimal(g.significance, 1))}{/if}
        {@render row(t('det.position'), `${Math.round(g.x)}, ${Math.round(g.y)}`)}
        {@render row(t('det.used'), g.used ? t('common.yes') : t('common.no'), t('det.usedHint'))}
      </dl>
    </div>
  {:else if tab === 'detection'}
    <p class="text-xs text-muted-foreground">{t('det.clickHint')}</p>
  {/if}
{/snippet}

<div class="flex flex-col gap-4 p-4" aria-busy={loading} data-tab={tab}>
  <div class="flex items-start justify-between gap-2">
    <p class="text-xs text-muted-foreground">{t(tab === 'detection' ? 'det.intro' : 'pre.intro')}</p>
    <!-- Live region, always present so that its changes are announced. -->
    <span class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground" role="status" aria-live="polite">
      {#if loading}
        <Loader2 class="size-3 animate-spin text-primary" aria-hidden="true" />
        {t('pre.computing')}
      {/if}
    </span>
  </div>

  <!-- Global summary -->
  {#if r && tab === 'detection'}
    <div
      class="flex flex-col gap-2 rounded-lg border p-3 text-xs"
      class:border-primary={selected === null}
      data-filter="overview"
      data-selected={selected === null}
    >
      <button type="button" class="text-left text-sm font-medium" onclick={overview} aria-pressed={selected === null}>
        {t('det.overview')}
      </button>
      <p class="text-muted-foreground">{t('det.overviewHint')}</p>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1">
        {#each SCRIPTS.filter((x) => (x === 'grid') === (pixel !== null)) as x (x)}
          {@const n = retained(x)}
          {@render row(t(`det.script.${x}`), `${int(n.kept)} / ${int(n.all)}`)}
        {/each}
      </dl>
      {#if selected === null}{@render guideDetails()}{/if}
      {#if pixel}<p>{t('det.pixelArt')}</p>{/if}
    </div>
  {:else if r}
    <dl
      class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 rounded-lg border p-3 text-xs transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-label={t('pre.summary')}
    >
      {@render row(t('pre.size'), `${r.sourceWidth}×${r.sourceHeight}${reduced ? ` → ${r.width}×${r.height}` : ''}`)}
      {#if reduced}
        <dt class="col-span-2 text-muted-foreground">
          {t('pre.reduced', { cap: decimal(r.pixelCap / (1 << 20), 0) })}
        </dt>
      {/if}
      {#if total > 0}
        {@render row(t('pre.timings.stepOne'), `${decimal(stepOneTotal, 0)} ms`)}
      {/if}
      {#if report}
        {@render row(t('pre.memory'), `${mb(report.memory)} MB`)}
      {/if}
    </dl>
  {:else if !error}
    <p class="flex items-center gap-2 text-xs text-muted-foreground" role="status">
      <Loader2 class="size-3 animate-spin" />
      {t('pre.waiting')}
    </p>
  {/if}

  <!-- Filters, in pipeline order -->
  <ol class="flex flex-col gap-2" aria-label={t(tab === 'detection' ? 'det.scripts' : 'pre.filters')} bind:this={list}>
    {#each filters as f (f.id)}
      {@const open = selected === f.id}
      {@const name = t(`pre.${f.id}.name`)}
      {@const skipped = pixel !== null && f.skippedInPixelArt === true}
      <li
        class="rounded-lg border"
        class:border-primary={open}
        class:opacity-60={skipped && !open}
        data-filter={f.id}
        data-selected={open}
        data-skipped={skipped}
      >
        <div class="flex items-center gap-2 p-2">
          {#if f.role === 'optional'}
            <Switch
              aria-label={t('pre.toggle', { name })}
              checked={isOn(options, f.id)}
              disabled={skipped}
              onCheckedChange={(on) => setOn(options, f.id, on)}
            />
          {:else}
            <Badge variant="outline" class="shrink-0" title={t(`pre.${f.id}.why` as 'pre.input.why')}>
              {t(`pre.role.${f.role}`)}
            </Badge>
          {/if}
          <button
            type="button"
            class="flex min-w-0 flex-1 items-center gap-1 text-left"
            aria-expanded={open}
            aria-controls="filter-{f.id}"
            onclick={() => select(f.id)}
          >
            <span class="flex min-w-0 flex-1 flex-col">
              <span class="text-sm font-medium">{name}</span>
              <span class="truncate text-xs text-muted-foreground" class:opacity-50={stale}>
                {skipped ? t('pre.notUsedInPixelArt') : headline(f.id)}
              </span>
            </span>
            {#if isManual(options, f.id)}
              <span class="size-1.5 shrink-0 rounded-full bg-primary" title={t('auto.manual')}></span>
            {/if}
            {#if open}<ChevronDown class="size-4 shrink-0" />{:else}<ChevronRight class="size-4 shrink-0" />{/if}
          </button>
        </div>
        {#if open}
          <div id="filter-{f.id}" class="flex flex-col gap-3 border-t p-3" class:opacity-50={stale} data-stale={stale}>
            <p class="text-xs text-muted-foreground">{t(`pre.${f.id}.description`)}</p>
            {#if skipped}
              <p class="text-xs font-medium" data-not-used>{t('pre.notUsedInPixelArt')}</p>
            {/if}
            {#if f.role === 'required'}
              <p class="text-xs">
                <span class="font-medium">{t(`pre.role.${f.role}`)}:</span>
                {t(`pre.${f.id}.why` as 'pre.input.why')}
              </p>
            {/if}

            {#if r && f.id === 'input'}
              <div class="flex flex-wrap gap-1">
                {#if r.jpeg}<Badge>{t('pre.input.jpeg')}</Badge>{/if}
                {#if r.small}<Badge variant="secondary">{t('pre.input.small')}</Badge>{/if}
                {#if r.transparent}<Badge variant="secondary">{t('pre.input.transparent')}</Badge>{/if}
                {#if !r.jpeg && !r.small && !r.transparent}
                  <Badge variant="outline">{t('pre.input.plain')}</Badge>
                {/if}
              </div>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(
                  t('pre.input.jpegScore'),
                  `${decimal(r.jpegScore, 2)} / ${decimal(r.jpegScoreThreshold, 2)}`,
                )}
                {@render row(
                  t('pre.input.jpegSignificance'),
                  `${r.jpegSignificance >= 1e6 ? '∞' : decimal(r.jpegSignificance, 1)} / ${decimal(r.jpegSignificanceThreshold, 1)}`,
                )}
                {@render row(t('pre.input.sigma0'), `${decimal(r.sigma0, 1)} px`)}
                {@render row(t('pre.features.colors'), int(r.features.colors), t('pre.features.hint'))}
                {@render row(t('pre.features.soft'), percent(r.features.soft), t('pre.features.hint'))}
                {@render row(t('pre.features.strokes'), int(r.features.strokes), t('pre.features.hint'))}
              </dl>
              <div class="flex items-center justify-between gap-2">
                <span id="jpeg-label" class="text-sm">{t('pre.input.jpegSetting')}</span>
                <AutoReset
                  manual={pre.jpeg !== null}
                  value={jpegMeasured ? t('common.yes') : t('common.no')}
                  setting={t('pre.input.jpegSetting')}
                  onReset={() => (options.preprocessing.jpeg = null)}
                />
              </div>
              <ToggleGroup.Root
                type="single"
                variant="outline"
                size="sm"
                class="w-full"
                aria-labelledby="jpeg-label"
                value={(pre.jpeg ?? jpegMeasured) ? 'yes' : 'no'}
                onValueChange={(v) => {
                  if (v) options.preprocessing.jpeg = v === 'yes';
                }}
              >
                <ToggleGroup.Item value="yes" class="flex-1">{t('common.yes')}</ToggleGroup.Item>
                <ToggleGroup.Item value="no" class="flex-1">{t('common.no')}</ToggleGroup.Item>
              </ToggleGroup.Root>
              <p class="text-xs text-muted-foreground">{t('pre.input.hint')}</p>
            {:else if r && f.id === 'noise'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {#each r.noise.channels as c, i (i)}
                  {@render row(
                    t('pre.noise.channel', { channel: channelNames[i] ?? '' }),
                    `${t('pre.noise.codes', { value: decimal(c.mean, 2) })}${c.sigmas.length ? ` (${range(c.sigmas, r.noise.floor)})` : ''}`,
                  )}
                {/each}
                {#if typeof r.noise.alpha === 'number'}
                  {@render row(t('pre.noise.alpha'), t('pre.noise.codes', { value: decimal(r.noise.alpha, 2) }))}
                {/if}
                {@render row(t('pre.noise.floor'), t('pre.noise.codes', { value: decimal(r.noise.floor, 1) }))}
                {@render row(
                  t('pre.noise.factor', { tile: r.noise.factorTile }),
                  `${decimal(r.noise.factor.median, 2)} (${decimal(r.noise.factor.min, 2)}–${decimal(r.noise.factor.max, 2)})`,
                )}
              </dl>
              {@render factorSlider(
                'noise-scale',
                t('pre.noise.scale'),
                pre.noiseScale,
                AUTO_VALUES.noiseScale,
                (v) => (options.preprocessing.noiseScale = v),
              )}
              <p class="text-xs text-muted-foreground">{t('pre.noise.hint')}</p>
            {:else if r && f.id === 'downscale'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(t('pre.size'), `${r.sourceWidth}×${r.sourceHeight}`)}
                {@render row(t('pre.downscale.analyzed'), `${r.width}×${r.height}`)}
                {@render row(t('pre.downscale.cap'), `${decimal(r.pixelCap / (1 << 20), 1)} MP`)}
              </dl>
              <p class="text-xs text-muted-foreground">{t('pre.downscale.hint')}</p>
            {:else if r && f.id === 'pixelArt'}
              {#if pixel}
                <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs" data-pixel-grid>
                  {@render row(
                    t('pre.pixelArt.cell'),
                    `${decimal(pixel.grid.spec.cellWidth, 2)} × ${decimal(pixel.grid.spec.cellHeight, 2)} px`,
                  )}
                  {@render row(
                    t('pre.pixelArt.offset'),
                    `${decimal(pixel.grid.spec.offsetX, 2)}, ${decimal(pixel.grid.spec.offsetY, 2)} px`,
                  )}
                  {@render row(t('pre.pixelArt.cells'), `${pixel.grid.columns} × ${pixel.grid.rows}`)}
                  {@render row(t('pre.pixelArt.quality'), percent(pixel.grid.quality), t('pre.pixelArt.qualityHint'))}
                  {@render row(t('pre.pixelArt.drift'), `${decimal(pixel.grid.drift, 2)} px`)}
                  {@render row(
                    t('pre.pixelArt.source'),
                    t(pixel.grid.manual ? 'pre.pixelArt.manual' : 'pre.pixelArt.detected'),
                  )}
                  {@render row(t('pre.pixelArt.colors'), `${pixel.cellColors} → ${pixel.colors}`)}
                </dl>
              {:else if pre.pixelArt !== 'off'}
                <p class="text-xs">{t('pre.pixelArt.none')}</p>
              {/if}
              {#if pre.pixelArt !== 'off'}
                <div class="flex flex-col gap-2" data-max-cells>
                  <div class="flex items-center justify-between gap-2">
                    <Label for="max-cells">{t('pre.pixelArt.maxCells')}</Label>
                    <span class="flex items-center gap-1.5">
                      <span class="text-xs text-muted-foreground tabular-nums">{pre.maxCells}</span>
                      <AutoReset
                        manual={pre.maxCells !== DEFAULT_OPTIONS.preprocessing.maxCells}
                        value={String(DEFAULT_OPTIONS.preprocessing.maxCells)}
                        setting={t('pre.pixelArt.maxCells')}
                        onReset={() => (options.preprocessing.maxCells = DEFAULT_OPTIONS.preprocessing.maxCells)}
                      />
                    </span>
                  </div>
                  <Slider
                    id="max-cells"
                    label={t('pre.pixelArt.maxCells')}
                    type="single"
                    min={MAX_CELLS_RANGE[0]}
                    max={MAX_CELLS_RANGE[1]}
                    step={16}
                    value={pre.maxCells}
                    onValueChange={(v) => {
                      if (v !== pre.maxCells) options.preprocessing.maxCells = v;
                    }}
                  />
                  <p class="text-xs text-muted-foreground">{t('pre.pixelArt.maxCellsHint')}</p>
                </div>
                <!-- Grid tool: draw a rectangle around one cell, then the grid is snapped from it. -->
                <div class="flex flex-col gap-2 rounded-md border p-2" data-grid-tool>
                  <p class="text-xs font-medium">{t('pre.pixelArt.gridTool')}</p>
                  <Button
                    variant={drawingSquare ? 'default' : 'outline'}
                    size="sm"
                    aria-pressed={drawingSquare}
                    onclick={() => (drawingSquare = !drawingSquare)}
                  >
                    {drawingSquare ? t('pre.pixelArt.drawing') : t('pre.pixelArt.draw')}
                  </Button>
                  {#if square}
                    <p class="text-xs tabular-nums" data-snap>
                      {#if square.fit}
                        {t('pre.pixelArt.snapped', {
                          cell: decimal(square.fit.spec.cellWidth, 2),
                          quality: percent(square.fit.quality),
                        })}
                      {:else}
                        {t('pre.pixelArt.snapping')}
                      {/if}
                    </p>
                    <Button variant="outline" size="sm" onclick={() => onKeepSquare?.()}>
                      {t('pre.pixelArt.keepSquare')}
                    </Button>
                  {/if}
                  {#if pre.pixelGrid}
                    {@const g = pre.pixelGrid}
                    <p class="text-xs text-muted-foreground">{t('pre.pixelArt.adjust')}</p>
                    <div class="grid grid-cols-2 gap-2">
                      {#each [['cellWidth', 0.05], ['cellHeight', 0.05], ['offsetX', 0.25], ['offsetY', 0.25]] as const as [key, step] (key)}
                        <label class="flex flex-col gap-0.5 text-xs">
                          <span class="text-muted-foreground">{t(`pre.pixelArt.spec.${key}`)}</span>
                          <input
                            type="number"
                            class="h-7 rounded-md border bg-background px-2 tabular-nums"
                            {step}
                            value={Math.round(g[key] * 1000) / 1000}
                            onchange={(e) => {
                              const v = Number((e.currentTarget as HTMLInputElement).value);
                              if (Number.isFinite(v) && (key.startsWith('offset') || v >= 1))
                                options.preprocessing.pixelGrid = { ...g, [key]: v };
                            }}
                          />
                        </label>
                      {/each}
                    </div>
                    <Button variant="outline" size="sm" onclick={() => (options.preprocessing.pixelGrid = null)}>
                      {t('pre.pixelArt.resetGrid')}
                    </Button>
                  {/if}
                </div>
              {/if}
              {#if pixel}
                <div class="flex flex-col gap-2">
                  <div class="flex items-center justify-between gap-2">
                    <Label for="pixel-merge">{t('pre.pixelArt.merge')}</Label>
                    <span class="flex items-center gap-1.5">
                      <span class="text-xs text-muted-foreground tabular-nums">{decimal(pixel.tolerance, 1)}</span>
                      <AutoReset
                        manual={pre.pixelMerge !== null}
                        value={t('auto.label')}
                        setting={t('pre.pixelArt.merge')}
                        onReset={() => (options.preprocessing.pixelMerge = null)}
                      />
                    </span>
                  </div>
                  <Slider
                    id="pixel-merge"
                    label={t('pre.pixelArt.merge')}
                    type="single"
                    min={0}
                    max={20}
                    step={0.1}
                    value={tenth(pre.pixelMerge ?? pixel.tolerance)}
                    onValueChange={(v) => {
                      // (The slider rounds the automatic value to its step: not a change.)
                      if (v !== tenth(pre.pixelMerge ?? pixel.tolerance)) options.preprocessing.pixelMerge = v;
                    }}
                  />
                  <p class="text-xs text-muted-foreground">{t('pre.pixelArt.mergeHint')}</p>
                </div>
                <div class="flex flex-col gap-2">
                  <div class="flex items-center justify-between gap-2">
                    <Label for="rounding">{t('pre.pixelArt.rounding')}</Label>
                    <span class="flex items-center gap-1.5">
                      <span class="text-xs text-muted-foreground tabular-nums">{percent(rounding)}</span>
                      <AutoReset
                        manual={options.rounding !== null}
                        value={percent(autoRounding(options.detail))}
                        setting={t('pre.pixelArt.rounding')}
                        onReset={() => (options.rounding = null)}
                      />
                    </span>
                  </div>
                  <Slider
                    id="rounding"
                    label={t('pre.pixelArt.rounding')}
                    type="single"
                    min={0}
                    max={1}
                    step={0.05}
                    value={rounding}
                    onValueChange={(v) => {
                      if (v !== rounding) options.rounding = v;
                    }}
                  />
                  <p class="text-xs text-muted-foreground">{t('pre.pixelArt.roundingHint')}</p>
                </div>
              {/if}
            {:else if r && f.id === 'grid'}
              {#if pixel}
                <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                  {@render row(
                    t('pre.pixelArt.cell'),
                    `${decimal(pixel.grid.spec.cellWidth, 2)} × ${decimal(pixel.grid.spec.cellHeight, 2)} px`,
                  )}
                  {@render row(t('pre.pixelArt.quality'), percent(pixel.grid.quality))}
                </dl>
              {/if}
            {:else if r && f.id === 'cleanup'}
              <div class="flex flex-col gap-2">
                <div class="flex items-center justify-between gap-2">
                  <Label for="denoise">{t('pre.cleanup.strength')}</Label>
                  <span class="flex items-center gap-1.5">
                    <span class="text-xs text-muted-foreground tabular-nums">
                      {percent(options.denoise ?? autoDenoise)}
                    </span>
                    <AutoReset
                      manual={options.denoise !== null}
                      value={percent(autoDenoise)}
                      setting={t('pre.cleanup.strength')}
                      onReset={() => (options.denoise = null)}
                    />
                  </span>
                </div>
                <Slider
                  id="denoise"
                  label={t('pre.cleanup.strength')}
                  type="single"
                  min={0}
                  max={1}
                  step={0.05}
                  value={options.denoise ?? autoDenoise}
                  onValueChange={(v) => {
                    if (v !== (options.denoise ?? autoDenoise)) options.denoise = v;
                  }}
                />
              </div>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(t('pre.cleanup.changed'), percent(r.cleanup.changed))}
                {@render row(
                  t('pre.cleanup.change'),
                  `${t('pre.noise.codes', { value: decimal(r.cleanup.meanChange, 1) })} (max ${decimal(r.cleanup.maxChange, 0)})`,
                )}
              </dl>
            {:else if r && f.id === 'edges'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(t('pre.edges.points'), `${int(r.edges.points)} / ${int(r.edges.candidates)}`)}
                {@render row(t('pre.edges.chains'), int(r.edges.chains))}
                {#if r.edges.strength}
                  {@render row(
                    t('pre.edges.strength'),
                    `${num(r.edges.strength.median)} (p90 ${num(r.edges.strength.p90)})`,
                  )}
                {/if}
                {#if r.blur}
                  {@render row(t('pre.edges.blur'), `${decimal(r.blur.median, 2)} px (p90 ${decimal(r.blur.p90, 2)})`)}
                {/if}
                {@render row(t('pre.edges.thresholds'), factor(r.edges.thresholdScale))}
                {@render row(
                  t('pre.edges.flags'),
                  `${int(r.edges.strokeFlanks)} · ${int(r.edges.crowded)} · ${int(r.edges.fallback)}`,
                )}
              </dl>
              {@render factorSlider(
                'edge-threshold',
                t('pre.edges.sensitivity'),
                det.edges.threshold,
                AUTO_VALUES.edgeThreshold,
                (v) => (options.detection.edges.threshold = v),
              )}
              <p class="text-xs text-muted-foreground">{t('pre.edges.hint')}</p>
              {@render inputSettings(
                'edges',
                det.edges.input.image,
                det.edges.input.blur,
                DEFAULT_OPTIONS.detection.edges.input,
                (image, blur) => (options.detection.edges.input = { image, blur }),
              )}
              <p class="text-xs text-muted-foreground">{t('det.input.edgesHint')}</p>
              {@render relevanceSlider('edges')}
              {@render guideDetails()}
            {:else if r && f.id === 'thresholds'}
              {#if !r.jpeg}
                <p class="text-xs">{t('pre.thresholds.inactive')}</p>
              {/if}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(t('pre.thresholds.raised'), int(r.edges.raisedTiles))}
                {@render row(t('pre.edges.thresholds'), factor(r.edges.thresholdScale))}
              </dl>
            {:else if r && f.id === 'strokes'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(
                  t('pre.strokes.ridges'),
                  `${int(r.edges.ridges)} (${int(r.edges.ridgePoints)} ${t('pre.strokes.points')})`,
                )}
                {@render row(t('pre.strokes.blobs'), int(r.edges.blobs))}
              </dl>
              {@render relevanceSlider('strokes')}
              {@render guideDetails()}
            {:else if r && f.id === 'shapes'}
              <div class="flex flex-col gap-2">
                <div class="flex items-center justify-between gap-2">
                  <Label for="min-significance">{t('pre.shapes.minSignificance')}</Label>
                  <span class="flex items-center gap-1.5">
                    <span class="text-xs text-muted-foreground tabular-nums">
                      {decimal(det.shapes.minSignificance, 0)}
                    </span>
                    <AutoReset
                      manual={det.shapes.minSignificance !== 0}
                      value="0"
                      setting={t('pre.shapes.minSignificance')}
                      onReset={() => (options.detection.shapes = { ...det.shapes, minSignificance: 0 })}
                    />
                  </span>
                </div>
                <Slider
                  id="min-significance"
                  label={t('pre.shapes.minSignificance')}
                  type="single"
                  min={0}
                  max={50}
                  step={1}
                  disabled={!det.shapes.enabled}
                  value={det.shapes.minSignificance}
                  onValueChange={(v) => {
                    if (v !== det.shapes.minSignificance)
                      options.detection.shapes = { ...det.shapes, minSignificance: v };
                  }}
                />
              </div>
              <table class="w-full text-xs" aria-label={t('pre.shapes.kinds')}>
                <thead>
                  <tr class="text-muted-foreground">
                    <th class="w-6 font-normal"><span class="sr-only">{t('pre.shapes.show')}</span></th>
                    <th class="text-left font-normal">{t('pre.shapes.kind')}</th>
                    <th class="text-right font-normal" title={t('pre.shapes.countsHint')}>{t('pre.shapes.counts')}</th>
                    <th class="w-10 text-right font-normal">{t('pre.shapes.use')}</th>
                  </tr>
                </thead>
                <tbody>
                  {#each SHAPE_KINDS as k (k)}
                    {@const c = kindCount(k)}
                    {@const kind = t(`guides.kind.${k}`)}
                    <tr data-kind={k}>
                      <td>
                        <Button
                          variant="ghost"
                          size="icon-xs"
                          aria-pressed={!hiddenKinds[k]}
                          aria-label={t('pre.shapes.showKind', { kind })}
                          onclick={() => (hiddenKinds = { ...hiddenKinds, [k]: !hiddenKinds[k] })}
                        >
                          {#if !hiddenKinds[k]}<Eye />{:else}<EyeOff />{/if}
                        </Button>
                      </td>
                      <td>
                        <span class="flex items-center gap-1.5">
                          <span class="size-2.5 rounded-full" style:background={GUIDE_COLORS[k]} aria-hidden="true"
                          ></span>
                          {kind}
                        </span>
                      </td>
                      <td class="text-right tabular-nums">
                        {c ? `${int(c.kept)} / ${int(c.detected)}` : '—'}
                      </td>
                      <td class="text-right">
                        <Switch
                          aria-label={t('pre.shapes.useKind', { kind })}
                          disabled={!det.shapes.enabled}
                          checked={det.shapes.kinds[k]}
                          onCheckedChange={(on) => setKind(k, on)}
                        />
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
              <p class="text-xs text-muted-foreground">{t('pre.shapes.countsHint')}</p>
              {@render relevanceSlider('shapes')}
              {@render guideDetails()}
            {:else if r && f.id === 'busy'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(
                  t('pre.busy.tiles', { tile: r.busy.tile }),
                  `${int(r.busy.busyTiles)} / ${int(r.busy.tiles)}`,
                )}
                {@render row(t('pre.busy.max'), decimal(r.busy.max, 2))}
              </dl>
            {:else if f.id === 'zones'}
              {@render inputSettings(
                'zones',
                zoneSettings.image,
                zoneSettings.blur,
                DEFAULT_ZONE_SETTINGS,
                (image, blur) => (zoneSettings = { ...zoneSettings, image, blur }),
              )}
              {#each [{ key: 'hueTolerance', min: 5, max: 90, step: 1, show: (v: number) => `${Math.round(v)}°` }, { key: 'grayChroma', min: 0, max: 0.15, step: 0.005, show: (v: number) => decimal(v, 3) }, { key: 'minArea', min: 0, max: 2000, step: 16, show: (v: number) => `${int(v)} px` }] as const as s (s.key)}
                <div class="flex flex-col gap-2">
                  <div class="flex items-center justify-between gap-2">
                    <Label for="zones-{s.key}">{t(`pre.zones.${s.key}`)}</Label>
                    <span class="flex items-center gap-1.5">
                      <span class="text-xs text-muted-foreground tabular-nums">{s.show(zoneSettings[s.key])}</span>
                      <AutoReset
                        manual={zoneSettings[s.key] !== DEFAULT_ZONE_SETTINGS[s.key]}
                        value={s.show(DEFAULT_ZONE_SETTINGS[s.key])}
                        setting={t(`pre.zones.${s.key}`)}
                        onReset={() => (zoneSettings = { ...zoneSettings, [s.key]: DEFAULT_ZONE_SETTINGS[s.key] })}
                      />
                    </span>
                  </div>
                  <Slider
                    id="zones-{s.key}"
                    label={t(`pre.zones.${s.key}`)}
                    type="single"
                    min={s.min}
                    max={s.max}
                    step={s.step}
                    value={zoneSettings[s.key]}
                    onValueChange={(v) => {
                      if (v !== zoneSettings[s.key]) zoneSettings = { ...zoneSettings, [s.key]: v };
                    }}
                  />
                </div>
              {/each}
            {/if}
            {@render viewControls(f.views)}
            {#if isManual(options, f.id)}
              <Button variant="outline" size="sm" onclick={() => resetFilter(options, f.id)}>
                {t('pre.resetFilter', { name })}
              </Button>
            {/if}
          </div>
        {/if}
      </li>
    {/each}
  </ol>

  <!-- Timings -->
  {#if r && total > 0 && tab === 'preprocessing'}
    <Collapsible.Root>
      <Collapsible.Trigger class="flex w-full items-center gap-1 text-sm font-medium">
        <ChevronRight class="size-4" />
        {t('pre.timings.title')}
      </Collapsible.Trigger>
      <Collapsible.Content>
        <dl class="mt-2 grid grid-cols-[1fr_auto] gap-x-3 gap-y-0.5 text-xs tabular-nums">
          {#each stepOneTimings as x (x.stage)}
            <dt class={x.stage.includes(':') ? 'pl-3 text-muted-foreground' : ''}>{x.stage}</dt>
            <dd class="text-right">{decimal(x.ms, 0)} ms</dd>
          {/each}
          <dt class="border-t pt-0.5 font-medium">{t('pre.timings.stepOne')}</dt>
          <dd class="border-t pt-0.5 text-right font-medium">{decimal(stepOneTotal, 0)} ms</dd>
          <dt class="text-muted-foreground">{t('pre.timings.session')}</dt>
          <dd class="text-right text-muted-foreground">{decimal(total, 0)} ms</dd>
        </dl>
      </Collapsible.Content>
    </Collapsible.Root>
  {/if}
</div>
