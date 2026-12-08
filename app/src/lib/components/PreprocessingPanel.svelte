<script lang="ts">
  // Pre-processing tab (docs/UI.md §3.1): the filters of step 1 in pipeline order, each with its
  // switch (or why it cannot be turned off), its results, its settings and its view.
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
    DEFAULT_ZONE_SETTINGS,
    type BaseShape,
    type LayerResult,
    type Options,
    type Preset,
    type ReportResult,
    type ShapeList,
    type ZoneSettings,
  } from '$lib/engine';
  import {
    FILTERS,
    SHAPE_KINDS,
    factorToSlider,
    isManual,
    isOn,
    resetFilter,
    setOn,
    sliderToFactor,
    type FilterId,
    type ShapeKind,
    type View,
  } from '$lib/filters';
  import { GUIDE_COLORS } from '$lib/guides';
  import { decimal, percent, t } from '$lib/i18n';

  let {
    options = $bindable(),
    report = null,
    selected = $bindable('shapes'),
    view = $bindable('shapes'),
    opacity = $bindable(1),
    dim = $bindable(false),
    layerResult = null,
    shapes = null,
    shownKinds = $bindable(),
    selectedShape = $bindable(null),
    zoneSettings = $bindable(),
    loading = false,
    error = null,
  }: {
    options: Options;
    report?: ReportResult | null;
    selected?: FilterId;
    view?: View;
    opacity?: number;
    dim?: boolean;
    /** The map shown (its description and cost), when the view is a map. */
    layerResult?: Omit<LayerResult, 'data'> | null;
    /** The base shapes of stage D, when the view shows them. */
    shapes?: ShapeList | null;
    /** Kinds of base shapes drawn over the image. */
    shownKinds: Record<ShapeKind, boolean>;
    selectedShape?: BaseShape | null;
    zoneSettings: ZoneSettings;
    /** A map or the summary is being computed (shown after a short delay by the caller). */
    loading?: boolean;
    error?: string | null;
  } = $props();

  // (Absent values arrive as `undefined` from the engine, `null` in the generated types.)
  const r = $derived(report?.report ?? null);
  const info = $derived(layerResult && layerResult.info.kind === view ? layerResult.info : null);
  const pre = $derived(options.preprocessing);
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
  const presets: Preset[] = ['logo', 'illustration', 'photo'];
  const autoPreset = $derived(r?.preset.preset ?? null);

  const kindCount = (k: ShapeKind) => r?.shapes.find((c) => c.kind === k);
  const shapesKept = $derived(r?.shapes.reduce((s, c) => s + c.kept, 0) ?? 0);
  const shapesDetected = $derived(r?.shapes.reduce((s, c) => s + c.detected, 0) ?? 0);

  function select(id: FilterId) {
    if (selected === id) return;
    selected = id;
    view = FILTERS.find((f) => f.id === id)!.views[0]!;
  }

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
      case 'preset':
        return t('pre.preset.headline', {
          preset: t(`preset.${options.preset ?? r.preset.preset}`),
          state: options.preset === null ? t('auto.label') : t('auto.manual'),
        });
      case 'input': {
        const tags = [
          r.jpeg ? t('pre.input.jpeg') : null,
          typeof r.pixelArtCell === 'number' ? t('pre.input.pixelArt', { cell: r.pixelArtCell }) : null,
          r.small ? t('pre.input.small') : null,
          r.transparent ? t('pre.input.transparent') : null,
        ].filter((x) => x !== null);
        return tags.length ? tags.join(' · ') : t('pre.input.plain');
      }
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
        if (!pre.localThresholds) return t('pre.off');
        return r.jpeg
          ? t('pre.thresholds.headline', { tiles: int(r.edges.raisedTiles) })
          : t('pre.thresholds.inactive');
      case 'strokes':
        return pre.strokes
          ? t('pre.strokes.headline', { strokes: int(r.edges.ridges), spots: int(r.edges.blobs) })
          : t('pre.off');
      case 'shapes':
        return pre.shapes.enabled
          ? t('pre.shapes.headline', { kept: int(shapesKept), detected: int(shapesDetected) })
          : t('pre.off');
      case 'busy':
        return t('pre.busy.headline', { tiles: int(r.busy.busyTiles), total: int(r.busy.tiles) });
      case 'zones':
        return t('pre.zones.headline');
    }
  }

  function setKind(k: ShapeKind, on: boolean) {
    options.preprocessing.shapes = {
      ...pre.shapes,
      kinds: { ...pre.shapes.kinds, [k]: on },
    };
  }

  const shapeTitle = (s: BaseShape) =>
    t('pre.shapes.item', {
      kind: t(`guides.kind.${s.kind}`),
      status: t(`pre.shapes.status.${s.status}`),
      significance: decimal(s.significance, 1),
      x: Math.round(s.x),
      y: Math.round(s.y),
    });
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

<div class="flex flex-col gap-4 p-4" aria-busy={loading}>
  <div class="flex items-start justify-between gap-2">
    <p class="text-xs text-muted-foreground">{t('pre.intro')}</p>
    <!-- Live region, always present so that its changes are announced. -->
    <span class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground" role="status" aria-live="polite">
      {#if loading}
        <Loader2 class="size-3 animate-spin text-primary" aria-hidden="true" />
        {t('pre.computing')}
      {/if}
    </span>
  </div>

  <!-- Global summary -->
  {#if r}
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
  <ol class="flex flex-col gap-2" aria-label={t('pre.filters')} bind:this={list}>
    {#each FILTERS as f (f.id)}
      {@const open = selected === f.id}
      {@const name = t(`pre.${f.id}.name`)}
      <li class="rounded-lg border" class:border-primary={open} data-filter={f.id} data-selected={open}>
        <div class="flex items-center gap-2 p-2">
          {#if f.role === 'optional'}
            <Switch
              aria-label={t('pre.toggle', { name })}
              checked={isOn(options, f.id)}
              onCheckedChange={(on) => setOn(options, f.id, on)}
            />
          {:else}
            <Badge variant="outline" class="shrink-0" title={t(`pre.${f.id}.why` as 'pre.preset.why')}>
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
              <span class="truncate text-xs text-muted-foreground" class:opacity-50={stale}>{headline(f.id)}</span>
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
            {#if f.role === 'required'}
              <p class="text-xs">
                <span class="font-medium">{t(`pre.role.${f.role}`)}:</span>
                {t(`pre.${f.id}.why` as 'pre.preset.why')}
              </p>
            {/if}

            {#if r && f.id === 'preset'}
              <div class="flex items-center justify-between gap-2">
                <span id="preset-label" class="text-sm font-medium">{t('preset.label')}</span>
                <AutoReset
                  manual={options.preset !== null}
                  value={autoPreset ? t(`preset.${autoPreset}`) : ''}
                  setting={t('preset.label')}
                  onReset={() => resetFilter(options, 'preset')}
                />
              </div>
              <ToggleGroup.Root
                type="single"
                variant="outline"
                class="w-full"
                aria-labelledby="preset-label"
                value={options.preset ?? autoPreset ?? ''}
                onValueChange={(v) => {
                  if (v) options.preset = v as Preset;
                }}
              >
                {#each presets as p (p)}
                  <ToggleGroup.Item value={p} class="flex-1">{t(`preset.${p}`)}</ToggleGroup.Item>
                {/each}
              </ToggleGroup.Root>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(
                  t('pre.preset.detected'),
                  `${t(`preset.${r.preset.preset}`)} · ${percent(r.preset.confidence)}`,
                )}
                {@render row(t('pre.preset.colors'), int(r.preset.features.colors))}
                {@render row(t('pre.preset.soft'), percent(r.preset.features.soft))}
                {@render row(t('pre.preset.strokes'), int(r.preset.features.strokes))}
              </dl>
              <p class="text-xs text-muted-foreground">{t('pre.preset.hint')}</p>
            {:else if r && f.id === 'input'}
              <div class="flex flex-wrap gap-1">
                {#if r.jpeg}<Badge>{t('pre.input.jpeg')}</Badge>{/if}
                {#if typeof r.pixelArtCell === 'number'}<Badge>
                    {t('pre.input.pixelArt', { cell: r.pixelArtCell })}
                  </Badge>{/if}
                {#if r.small}<Badge variant="secondary">{t('pre.input.small')}</Badge>{/if}
                {#if r.transparent}<Badge variant="secondary">{t('pre.input.transparent')}</Badge>{/if}
                {#if !r.jpeg && typeof r.pixelArtCell !== 'number' && !r.small && !r.transparent}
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
              <div class="flex items-center justify-between gap-2">
                <Label for="pixel-art">{t('pre.input.pixelArtSetting')}</Label>
                <span class="flex items-center gap-2">
                  <AutoReset
                    manual={!pre.pixelArt}
                    value={t('common.on')}
                    setting={t('pre.input.pixelArtSetting')}
                    onReset={() => (options.preprocessing.pixelArt = true)}
                  />
                  <Switch id="pixel-art" bind:checked={options.preprocessing.pixelArt} />
                </span>
              </div>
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
            {:else if r && f.id === 'cleanup'}
              <div class="flex flex-col gap-2">
                <div class="flex items-center justify-between gap-2">
                  <Label for="denoise">{t('pre.cleanup.strength')}</Label>
                  <span class="flex items-center gap-1.5">
                    <span class="text-xs text-muted-foreground tabular-nums">
                      {percent(options.denoise ?? AUTO_VALUES.denoise)}
                    </span>
                    <AutoReset
                      manual={options.denoise !== null}
                      value={percent(AUTO_VALUES.denoise)}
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
                  value={options.denoise ?? AUTO_VALUES.denoise}
                  onValueChange={(v) => {
                    if (v !== (options.denoise ?? AUTO_VALUES.denoise)) options.denoise = v;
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
                pre.edgeThreshold,
                AUTO_VALUES.edgeThreshold,
                (v) => (options.preprocessing.edgeThreshold = v),
              )}
              <p class="text-xs text-muted-foreground">{t('pre.edges.hint')}</p>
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
              {#if typeof r.pixelArtCell === 'number'}
                <p class="text-xs">{t('pre.strokes.pixelArt')}</p>
              {/if}
            {:else if r && f.id === 'shapes'}
              <div class="flex flex-col gap-2">
                <div class="flex items-center justify-between gap-2">
                  <Label for="min-significance">{t('pre.shapes.minSignificance')}</Label>
                  <span class="flex items-center gap-1.5">
                    <span class="text-xs text-muted-foreground tabular-nums">
                      {decimal(pre.shapes.minSignificance, 0)}
                    </span>
                    <AutoReset
                      manual={pre.shapes.minSignificance !== 0}
                      value="0"
                      setting={t('pre.shapes.minSignificance')}
                      onReset={() => (options.preprocessing.shapes = { ...pre.shapes, minSignificance: 0 })}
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
                  disabled={!pre.shapes.enabled}
                  value={pre.shapes.minSignificance}
                  onValueChange={(v) => {
                    if (v !== pre.shapes.minSignificance)
                      options.preprocessing.shapes = { ...pre.shapes, minSignificance: v };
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
                          aria-pressed={shownKinds[k]}
                          aria-label={t('pre.shapes.showKind', { kind })}
                          onclick={() => (shownKinds = { ...shownKinds, [k]: !shownKinds[k] })}
                        >
                          {#if shownKinds[k]}<Eye />{:else}<EyeOff />{/if}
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
                        {c ? `${int(c.kept)} / ${int(c.detected)} · ${int(c.followed)}` : '—'}
                      </td>
                      <td class="text-right">
                        <Switch
                          aria-label={t('pre.shapes.useKind', { kind })}
                          disabled={!pre.shapes.enabled}
                          checked={pre.shapes.kinds[k]}
                          onCheckedChange={(on) => setKind(k, on)}
                        />
                      </td>
                    </tr>
                  {/each}
                </tbody>
              </table>
              <p class="text-xs text-muted-foreground">{t('pre.shapes.countsHint')}</p>
              {#if shapes && shapes.omitted > 0}
                <p class="text-xs text-muted-foreground">{t('pre.shapes.omitted', { count: shapes.omitted })}</p>
              {/if}
              {#if selectedShape}
                <div class="rounded-md border p-2 text-xs" aria-live="polite" data-selected-shape>
                  <p class="font-medium">{shapeTitle(selectedShape)}</p>
                  <p class="text-muted-foreground">
                    {t(`pre.shapes.size.${selectedShape.kind}` as 'pre.shapes.size.segment', {
                      value: decimal(selectedShape.size, 1),
                    })}
                  </p>
                </div>
              {:else}
                <p class="text-xs text-muted-foreground">{t('pre.shapes.clickHint')}</p>
              {/if}
            {:else if r && f.id === 'busy'}
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
                {@render row(
                  t('pre.busy.tiles', { tile: r.busy.tile }),
                  `${int(r.busy.busyTiles)} / ${int(r.busy.tiles)}`,
                )}
                {@render row(t('pre.busy.max'), decimal(r.busy.max, 2))}
              </dl>
            {:else if f.id === 'zones'}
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
            {#if f.role !== 'required' || f.id !== 'preset'}
              {@render viewControls(f.views)}
            {/if}
            {#if isManual(options, f.id) && f.id !== 'preset'}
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
  {#if r && total > 0}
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
