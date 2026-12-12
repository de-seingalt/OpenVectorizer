<script lang="ts">
  // Pre-processing tab (docs/UI.md §3.1, §8): the raster filters in pipeline order, one section
  // each. A section shows its name, its switch and a status in plain words; opened, its 1–3
  // settings and its view. Figures, timings and method explanations are in "Technical details".
  import { Check, ChevronRight, Loader2 } from '@lucide/svelte';
  import AutoReset from '$lib/components/AutoReset.svelte';
  import TechDetails from '$lib/components/TechDetails.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Button } from '$lib/components/ui/button';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Label } from '$lib/components/ui/label';
  import { Separator } from '$lib/components/ui/separator';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { HEAT_GRADIENT, heatValue } from '$lib/analysis';
  import {
    AUTO_VALUES,
    DEFAULT_OPTIONS,
    MAX_CELLS_RANGE,
    autoRounding,
    driven,
    type GridFit,
    type LayerResult,
    type Options,
    type ReportResult,
  } from '$lib/engine';
  import {
    FILTERS,
    cleanupLevel,
    factorToSlider,
    grainLevel,
    isManual,
    isOn,
    resetFilter,
    setOn,
    sliderToFactor,
    type FilterId,
    type View,
  } from '$lib/filters';
  import type { Rect } from '$lib/components/Viewer.svelte';
  import { decimal, percent, t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

  let {
    options = $bindable(),
    report = null,
    selected = $bindable(null),
    view = $bindable('original'),
    opacity = $bindable(1),
    dim = $bindable(false),
    layerResult = null,
    drawingSquare = $bindable(false),
    square = null,
    onKeepSquare,
    loading = false,
    error = null,
  }: {
    options: Options;
    report?: ReportResult | null;
    /** The open section (`null`: none). */
    selected?: FilterId | null;
    view?: View;
    opacity?: number;
    dim?: boolean;
    /** The map shown (its description and cost), when the view is a map. */
    layerResult?: Omit<LayerResult, 'data'> | null;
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
  const mb = (bytes: number) => decimal(bytes / (1024 * 1024), 1);
  /** A value with a sensible number of decimals. */
  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  const factor = (v: number) => `×${decimal(v, v === Math.round(v) ? 0 : 2)}`;
  const tenth = (v: number) => Math.round(v * 10) / 10;
  /** The results on screen are the previous ones while newer ones are computed. */
  const stale = $derived(loading && r !== null);
  const reduced = $derived(r !== null && (r.width !== r.sourceWidth || r.height !== r.sourceHeight));
  /** JPEG as measured, before any override. */
  const jpegMeasured = $derived(
    r !== null && r.jpegScore >= r.jpegScoreThreshold && r.jpegSignificance >= r.jpegSignificanceThreshold,
  );
  const meanNoise = $derived(
    r ? r.noise.channels.reduce((s, c) => s + c.mean, 0) / Math.max(1, r.noise.channels.length) : 0,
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

  /** The image is traced as pixel art (its own pipeline: the other detections are skipped). */
  const pixel = $derived(r?.pixelArt ?? null);
  /** The values that the Detail slider gives the settings left on automatic. */
  const autoDenoise = $derived(driven(options.detail).denoise);
  const rounding = $derived(options.rounding ?? autoRounding(options.detail));
  const filters = $derived(FILTERS.filter((f) => f.tab === 'preprocessing'));

  /** Opens a section (its most useful view) or, with `''`, closes the open one. */
  function select(value: string) {
    const f = FILTERS.find((x) => x.id === value);
    selected = f?.id ?? null;
    view = f ? f.views[0]! : 'original';
  }

  // Keep the open section in sight.
  let list = $state<HTMLElement>();
  $effect(() => {
    const id = selected;
    const card = list?.querySelector(`[data-filter="${id}"]`);
    if (card && 'scrollIntoView' in card) requestAnimationFrame(() => card.scrollIntoView({ block: 'nearest' }));
  });

  /** The status of a filter in plain words, shown under its name. */
  function status(id: FilterId): string {
    if (!r) return '';
    switch (id) {
      case 'input':
        return [
          t(r.jpeg ? 'pre.input.status.jpeg' : 'pre.input.status.noJpeg'),
          r.small ? t('pre.input.status.small') : null,
          r.transparent ? t('pre.input.status.transparent') : null,
        ]
          .filter((x) => x !== null)
          .join(' · ');
      case 'noise':
        return t(`pre.noise.status.${grainLevel(meanNoise)}`);
      case 'downscale':
        return t(reduced ? 'pre.downscale.status.reduced' : 'pre.downscale.status.full');
      case 'pixelArt':
        // The switch allows the detection; the status says what it decided (auto, on, off).
        if (pre.pixelArt === 'off') return t('pre.off');
        if (!pixel) return t(pre.pixelArt === 'on' ? 'pre.pixelArt.status.forced' : 'pre.pixelArt.status.none');
        return t(
          pixel.grid.manual
            ? 'pre.pixelArt.status.manual'
            : pre.pixelArt === 'on'
              ? 'pre.pixelArt.status.forcedGrid'
              : 'pre.pixelArt.status.found',
          { columns: pixel.grid.columns, rows: pixel.grid.rows },
        );
      case 'cleanup':
        return isOn(options, 'cleanup')
          ? t(`pre.cleanup.status.${cleanupLevel(r.cleanup.changed, r.cleanup.meanChange)}`)
          : t('pre.off');
      default:
        return '';
    }
  }

  /** The explanation of a view, for the Technical details (the pre-processing views). */
  const VIEW_DETAILS = ['original', 'blocks', 'noise', 'pixelArt', 'cleaned', 'removed'] as const;
  const viewDetail = (v: View) =>
    (VIEW_DETAILS as readonly View[]).includes(v)
      ? t(`pre.views.${v as (typeof VIEW_DETAILS)[number]}.detail`, { gain: info?.gain ?? 8 })
      : '';
</script>

{#snippet row(label: string, value: string, hint: string = '')}
  <dt title={hint || undefined}>{label}</dt>
  <dd class="text-right text-foreground tabular-nums">{value}</dd>
{/snippet}

{#snippet facts(rows: [string, string][])}
  <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
    {#each rows as [label, value] (label)}{@render row(label, value)}{/each}
  </dl>
{/snippet}

{#snippet setting(
  id: string,
  label: string,
  value: string,
  auto: { manual: boolean; value: string; reset: () => void },
)}
  <div class="flex items-center justify-between gap-2">
    <Label for={id}>{label}</Label>
    <span class="flex items-center gap-1.5">
      {#if value}<span class="text-xs text-muted-foreground tabular-nums">{value}</span>{/if}
      <AutoReset quiet manual={auto.manual} value={auto.value} setting={label} onReset={auto.reset} />
    </span>
  </div>
{/snippet}

{#snippet help(text: string)}
  <p class="text-xs text-muted-foreground">{text}</p>
{/snippet}

{#snippet viewControls(views: readonly View[])}
  <div class="flex flex-col gap-2" id="layer-legend" aria-live="polite">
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
    {#if info && info.encoding === 'heat'}
      {#if info.counts[0] === 0}
        <p class="text-xs">{t('pre.legend.empty')}</p>
      {:else}
        <div class="flex flex-col gap-1" data-legend="heat">
          <div class="h-2 rounded-sm" style:background={HEAT_GRADIENT} aria-hidden="true"></div>
          <div class="flex justify-between text-xs text-muted-foreground tabular-nums">
            {#if prefs.technical}
              <span>{num(heatValue(info, 1))}</span>
              {#if info.log}<span>{num(heatValue(info, 128))}</span>{/if}
              <span>{info.kind === 'noise' ? '≥ ' : ''}{num(heatValue(info, 255))}</span>
            {:else}
              <span>{t('pre.legend.less')}</span>
              <span>{t('pre.legend.more')}</span>
            {/if}
          </div>
        </div>
      {/if}
    {/if}
    {#if error}
      <p class="text-xs text-destructive" role="alert">{error}</p>
    {/if}
    {#if view !== 'original'}
      <Collapsible.Root>
        <Collapsible.Trigger
          class="group flex items-center gap-1 rounded-sm text-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none"
          data-display
        >
          <ChevronRight class="size-3.5 transition-transform group-data-[state=open]:rotate-90" aria-hidden="true" />
          {t('pre.display')}
        </Collapsible.Trigger>
        <Collapsible.Content class="mt-2 flex flex-col gap-2">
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
        </Collapsible.Content>
      </Collapsible.Root>
    {/if}
  </div>
{/snippet}

{#snippet viewTech()}
  <p>{t(`pre.views.${view}.hint`)}</p>
  <p>{t('pre.tech.view', { view: t(`pre.views.${view}.label`), detail: viewDetail(view) })}</p>
  {#if layerResult && info}
    <p class="tabular-nums">
      {t('pre.cost', {
        ms: Math.round(layerResult.ms),
        width: info.width,
        height: info.height,
        memory: mb(layerResult.memory),
      })}
    </p>
    {#if info.encoding === 'heat' && (info.kind === 'noise' || info.kind === 'blocks')}
      <p>{t(`pre.unit.${info.kind as 'noise'}`)}</p>
    {/if}
  {/if}
{/snippet}

<div class="flex flex-col gap-4 p-4" aria-busy={loading} data-tab="preprocessing">
  <div class="flex items-start justify-between gap-2">
    <p class="text-xs text-muted-foreground">{t('pre.intro')}</p>
    <!-- Live region, always present so that its changes are announced. -->
    <span class="flex shrink-0 items-center gap-1 text-xs text-muted-foreground" role="status" aria-live="polite">
      {#if loading}
        <Loader2 class="size-3 animate-spin text-primary" aria-hidden="true" />
        {t('pre.computing')}
      {:else if !r && !error}
        <Loader2 class="size-3 animate-spin" aria-hidden="true" />
        {t('pre.waiting')}
      {/if}
    </span>
  </div>

  <!-- Filters, in pipeline order: one section open at a time; its header closes it again. -->
  <section aria-label={t('pre.filters')} bind:this={list}>
    <Accordion.Root type="single" value={selected ?? ''} onValueChange={select} class="gap-2">
      {#each filters as f (f.id)}
        {@const open = selected === f.id}
        {@const name = t(`pre.${f.id}.name` as 'pre.input.name')}
        {@const skipped = pixel !== null && f.skippedInPixelArt === true}
        <Accordion.Item
          value={f.id}
          class="rounded-lg border not-last:border-b {open ? 'border-primary/60' : ''} {skipped && !open
            ? 'opacity-60'
            : ''}"
          data-filter={f.id}
          data-selected={open}
          data-skipped={skipped}
        >
          <div class="flex items-center gap-2 px-2">
            {#if f.role === 'optional'}
              <Switch
                aria-label={f.id === 'pixelArt' ? t('pre.pixelArt.detect') : t('pre.toggle', { name })}
                title={f.id === 'pixelArt' ? t('pre.pixelArt.detect') : undefined}
                checked={isOn(options, f.id)}
                disabled={skipped}
                onCheckedChange={(on) => setOn(options, f.id, on)}
              />
            {:else}
              <span
                class="flex w-8 shrink-0 justify-center text-muted-foreground"
                title={t('pre.alwaysOn', { why: t(`pre.${f.id}.why` as 'pre.input.why') })}
              >
                <Check class="size-4" aria-hidden="true" />
                <span class="sr-only">{t('pre.alwaysOnShort')}</span>
              </span>
            {/if}
            <div class="min-w-0 flex-1">
              <Accordion.Trigger class="items-center gap-2 py-2 hover:no-underline">
                <span class="flex min-w-0 flex-1 flex-col">
                  <span class="text-sm font-medium">{name}</span>
                  <span class="truncate text-xs font-normal text-muted-foreground" class:opacity-50={stale}>
                    {skipped ? t('pre.notUsedInPixelArt') : status(f.id)}
                  </span>
                </span>
                {#if isManual(options, f.id)}
                  <span class="size-1.5 shrink-0 rounded-full bg-primary" title={t('auto.manual')}></span>
                {/if}
              </Accordion.Trigger>
            </div>
          </div>
          <Accordion.Content class="flex flex-col gap-3 border-t px-3 pt-3 pb-3 [&_p:not(:last-child)]:mb-0">
            <!-- (Rendered only while open: the sections share element ids.) -->
            {#if open}
              <div class="flex flex-col gap-3" class:opacity-50={stale} data-stale={stale}>
                {@render help(t(`pre.${f.id}.help` as 'pre.input.help'))}
                {#if skipped}
                  <p class="text-xs font-medium" data-not-used>{t('pre.notUsedInPixelArt')}</p>
                {/if}

                {#if r && f.id === 'input'}
                  <div class="flex flex-col gap-2">
                    <span id="jpeg-label" class="text-sm">{t('pre.input.jpegSetting')}</span>
                    <div class="flex items-center gap-2">
                      <ToggleGroup.Root
                        type="single"
                        variant="outline"
                        size="sm"
                        class="flex-1"
                        aria-labelledby="jpeg-label"
                        value={(pre.jpeg ?? jpegMeasured) ? 'yes' : 'no'}
                        onValueChange={(v) => {
                          if (v) options.preprocessing.jpeg = v === 'yes';
                        }}
                      >
                        <ToggleGroup.Item value="yes" class="flex-1">{t('common.yes')}</ToggleGroup.Item>
                        <ToggleGroup.Item value="no" class="flex-1">{t('common.no')}</ToggleGroup.Item>
                      </ToggleGroup.Root>
                      <AutoReset
                        quiet
                        manual={pre.jpeg !== null}
                        value={jpegMeasured ? t('common.yes') : t('common.no')}
                        setting={t('pre.input.jpegSetting')}
                        onReset={() => (options.preprocessing.jpeg = null)}
                      />
                    </div>
                  </div>
                {:else if r && f.id === 'noise'}
                  <div class="flex flex-col gap-2">
                    {@render setting(
                      'noise-scale',
                      t('pre.noise.scale'),
                      factor(pre.noiseScale ?? AUTO_VALUES.noiseScale),
                      {
                        manual: pre.noiseScale !== null,
                        value: factor(AUTO_VALUES.noiseScale),
                        reset: () => (options.preprocessing.noiseScale = null),
                      },
                    )}
                    <Slider
                      id="noise-scale"
                      label={t('pre.noise.scale')}
                      type="single"
                      min={-2}
                      max={2}
                      step={0.25}
                      value={factorToSlider(pre.noiseScale ?? AUTO_VALUES.noiseScale)}
                      onValueChange={(v) => {
                        const x = sliderToFactor(v);
                        if (x !== (pre.noiseScale ?? AUTO_VALUES.noiseScale)) options.preprocessing.noiseScale = x;
                      }}
                    />
                  </div>
                {:else if r && f.id === 'pixelArt'}
                  {#if pixel}
                    <div class="flex flex-col gap-2">
                      {@render setting('rounding', t('pre.pixelArt.rounding'), percent(rounding), {
                        manual: options.rounding !== null,
                        value: percent(autoRounding(options.detail)),
                        reset: () => (options.rounding = null),
                      })}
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
                    </div>
                    <div class="flex flex-col gap-2">
                      {@render setting('pixel-merge', t('pre.pixelArt.merge'), '', {
                        manual: pre.pixelMerge !== null,
                        value: '',
                        reset: () => (options.preprocessing.pixelMerge = null),
                      })}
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
                    </div>
                  {/if}
                  <!-- Grid tool: draw a rectangle around one cell, then the grid is snapped from it. -->
                  <div class="flex flex-col gap-2" data-grid-tool>
                    {#if !pixel && pre.pixelArt !== 'on'}
                      <Button variant="outline" size="sm" onclick={() => (options.preprocessing.pixelArt = 'on')}>
                        {t('pre.pixelArt.force')}
                      </Button>
                    {/if}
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
                          {t('pre.pixelArt.snapped', { cell: decimal(square.fit.spec.cellWidth, 2) })}
                        {:else}
                          {t('pre.pixelArt.snapping')}
                        {/if}
                      </p>
                      <Button variant="ghost" size="sm" onclick={() => onKeepSquare?.()}>
                        {t('pre.pixelArt.keepSquare')}
                      </Button>
                    {/if}
                    {#if pre.pixelGrid}
                      <Button variant="ghost" size="sm" onclick={() => (options.preprocessing.pixelGrid = null)}>
                        {t('pre.pixelArt.resetGrid')}
                      </Button>
                    {/if}
                  </div>
                {:else if r && f.id === 'cleanup'}
                  <div class="flex flex-col gap-2">
                    {@render setting('denoise', t('pre.cleanup.strength'), percent(options.denoise ?? autoDenoise), {
                      manual: options.denoise !== null,
                      value: percent(autoDenoise),
                      reset: () => (options.denoise = null),
                    })}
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
                {/if}

                {@render viewControls(f.views)}
                {#if isManual(options, f.id)}
                  <Button variant="ghost" size="sm" class="self-start" onclick={() => resetFilter(options, f.id)}>
                    {t('pre.reset')}
                  </Button>
                {/if}

                {#if r}
                  <TechDetails>
                    <p>{t(`pre.${f.id}.description` as 'pre.input.description')}</p>
                    {#if f.role === 'required'}
                      <p>{t('pre.alwaysOn', { why: t(`pre.${f.id}.why` as 'pre.input.why') })}</p>
                    {/if}
                    {#if f.id === 'input'}
                      {@render facts([
                        [t('pre.input.jpegScore'), `${decimal(r.jpegScore, 2)} / ${decimal(r.jpegScoreThreshold, 2)}`],
                        [
                          t('pre.input.jpegSignificance'),
                          `${r.jpegSignificance >= 1e6 ? '∞' : decimal(r.jpegSignificance, 1)} / ${decimal(r.jpegSignificanceThreshold, 1)}`,
                        ],
                        [t('pre.input.sigma0'), `${decimal(r.sigma0, 1)} px`],
                        [t('pre.features.colors'), int(r.features.colors)],
                        [t('pre.features.soft'), percent(r.features.soft)],
                        [t('pre.features.strokes'), int(r.features.strokes)],
                      ])}
                      <p>{t('pre.features.hint')}</p>
                    {:else if f.id === 'noise'}
                      <p>{t('pre.noise.scaleHint')}</p>
                      {@render facts([
                        [t('pre.noise.mean'), t('pre.noise.codes', { value: decimal(meanNoise, 2) })],
                        ...r.noise.channels.map((c, i): [string, string] => [
                          t('pre.noise.channel', { channel: channelNames[i] ?? '' }),
                          `${t('pre.noise.codes', { value: decimal(c.mean, 2) })}${c.sigmas.length ? ` (${range(c.sigmas, r.noise.floor)})` : ''}`,
                        ]),
                        ...(typeof r.noise.alpha === 'number'
                          ? [
                              [t('pre.noise.alpha'), t('pre.noise.codes', { value: decimal(r.noise.alpha, 2) })] as [
                                string,
                                string,
                              ],
                            ]
                          : []),
                        [t('pre.noise.floor'), t('pre.noise.codes', { value: decimal(r.noise.floor, 1) })],
                        [
                          t('pre.noise.factor', { tile: r.noise.factorTile }),
                          `${decimal(r.noise.factor.median, 2)} (${decimal(r.noise.factor.min, 2)}–${decimal(r.noise.factor.max, 2)})`,
                        ],
                      ])}
                    {:else if f.id === 'downscale'}
                      {@render facts([
                        [t('pre.tech.size'), `${r.sourceWidth}×${r.sourceHeight}`],
                        [t('pre.downscale.analyzed'), `${r.width}×${r.height}`],
                        [t('pre.downscale.cap'), `${decimal(r.pixelCap / (1 << 20), 1)} MP`],
                      ])}
                    {:else if f.id === 'pixelArt'}
                      {#if pixel}
                        <p>{t('pre.pixelArt.roundingHint')}</p>
                        <p>{t('pre.pixelArt.mergeHint')}</p>
                        <div data-pixel-grid>
                          {@render facts([
                            [
                              t('pre.pixelArt.cell'),
                              `${decimal(pixel.grid.spec.cellWidth, 2)} × ${decimal(pixel.grid.spec.cellHeight, 2)} px`,
                            ],
                            [
                              t('pre.pixelArt.offset'),
                              `${decimal(pixel.grid.spec.offsetX, 2)}, ${decimal(pixel.grid.spec.offsetY, 2)} px`,
                            ],
                            [t('pre.pixelArt.cells'), `${pixel.grid.columns} × ${pixel.grid.rows}`],
                            [t('pre.pixelArt.quality'), percent(pixel.grid.quality)],
                            [t('pre.pixelArt.drift'), `${decimal(pixel.grid.drift, 2)} px`],
                            [
                              t('pre.pixelArt.source'),
                              t(pixel.grid.manual ? 'pre.pixelArt.manual' : 'pre.pixelArt.detected'),
                            ],
                            [t('pre.pixelArt.colors'), `${pixel.cellColors} → ${pixel.colors}`],
                            [t('pre.pixelArt.merge'), decimal(pixel.tolerance, 1)],
                          ])}
                        </div>
                        <p>{t('pre.pixelArt.qualityHint')}</p>
                      {/if}
                      {#if square?.fit}
                        <p class="tabular-nums">
                          {t('pre.pixelArt.snapQuality', { quality: percent(square.fit.quality) })}
                        </p>
                      {/if}
                      {#if pre.pixelArt !== 'off'}
                        <div class="flex flex-col gap-2 text-foreground" data-max-cells>
                          {@render setting('max-cells', t('pre.pixelArt.maxCells'), String(pre.maxCells), {
                            manual: pre.maxCells !== DEFAULT_OPTIONS.preprocessing.maxCells,
                            value: String(DEFAULT_OPTIONS.preprocessing.maxCells),
                            reset: () => (options.preprocessing.maxCells = DEFAULT_OPTIONS.preprocessing.maxCells),
                          })}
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
                          {@render help(t('pre.pixelArt.maxCellsHint'))}
                        </div>
                      {/if}
                      {#if pre.pixelGrid}
                        {@const g = pre.pixelGrid}
                        <p>{t('pre.pixelArt.adjust')}</p>
                        <div class="grid grid-cols-2 gap-2">
                          {#each [['cellWidth', 0.05], ['cellHeight', 0.05], ['offsetX', 0.25], ['offsetY', 0.25]] as const as [key, step] (key)}
                            <label class="flex flex-col gap-0.5">
                              <span>{t(`pre.pixelArt.spec.${key}`)}</span>
                              <input
                                type="number"
                                class="h-7 rounded-md border bg-background px-2 text-foreground tabular-nums"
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
                      {/if}
                    {:else if f.id === 'cleanup'}
                      {@render facts([
                        [t('pre.cleanup.changed'), percent(r.cleanup.changed)],
                        [
                          t('pre.cleanup.change'),
                          `${t('pre.noise.codes', { value: decimal(r.cleanup.meanChange, 1) })} (max ${decimal(r.cleanup.maxChange, 0)})`,
                        ],
                      ])}
                    {/if}
                    {@render viewTech()}
                  </TechDetails>
                {/if}
              </div>
            {/if}
          </Accordion.Content>
        </Accordion.Item>
      {/each}
    </Accordion.Root>
  </section>

  <!-- The step as a whole: its figures, and the global switch of the technical details. -->
  <Separator />
  {#if r}
    <TechDetails>
      <dl class="grid grid-cols-[1fr_auto] gap-x-3 gap-y-0.5 tabular-nums" aria-label={t('pre.summary')}>
        {@render row(
          t('pre.tech.size'),
          `${r.sourceWidth}×${r.sourceHeight}${reduced ? ` → ${r.width}×${r.height}` : ''}`,
        )}
        {#if report}{@render row(t('pre.memory'), `${mb(report.memory)} MB`)}{/if}
        {#each stepOneTimings as x (x.stage)}
          <dt class={x.stage.includes(':') ? 'pl-3' : ''}>{x.stage}</dt>
          <dd class="text-right text-foreground">{decimal(x.ms, 0)} ms</dd>
        {/each}
        {#if total > 0}
          <dt class="border-t pt-0.5 font-medium">{t('pre.timings.stepOne')}</dt>
          <dd class="border-t pt-0.5 text-right font-medium text-foreground">{decimal(stepOneTotal, 0)} ms</dd>
          <dt>{t('pre.timings.session')}</dt>
          <dd class="text-right text-foreground">{decimal(total, 0)} ms</dd>
        {/if}
      </dl>
    </TechDetails>
  {/if}
  <div class="flex items-center justify-between gap-3">
    <Label for="show-technical" class="text-xs font-normal text-muted-foreground">{t('tech.show')}</Label>
    <Switch id="show-technical" checked={prefs.technical} onCheckedChange={(on) => (prefs.technical = on)} />
  </div>
</div>
