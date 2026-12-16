<script lang="ts">
  // Expert › Raster › Preparation (docs/UI.md §3.1, §8, §9): the raster filters in pipeline order,
  // one section each. A section shows its name, its switch and a status in plain words; opened,
  // its 1–3 settings and its one view. Figures, timings and method explanations are in "Technical
  // details".
  import { Loader2 } from '@lucide/svelte';
  import AutoReset from '$lib/components/AutoReset.svelte';
  import TechDetails from '$lib/components/TechDetails.svelte';
  import ViewControls from '$lib/components/ViewControls.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import StepSection from '$lib/components/StepSection.svelte';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import * as RadioGroup from '$lib/components/ui/radio-group';
  import { Separator } from '$lib/components/ui/separator';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import {
    AUTO_VALUES,
    DEFAULT_OPTIONS,
    MAX_CELLS_RANGE,
    autoRounding,
    type CleanupReport,
    type GridFit,
    type LayerResult,
    type Options,
    type ReportResult,
  } from '$lib/engine';
  import {
    FILTERS,
    SIZE_CHOICES,
    cleanupLevel,
    factorToSlider,
    grainLevel,
    isManual,
    isOn,
    resetFilter,
    setOn,
    sizeAnalyzed,
    sizeChoice,
    sizeTooSmall,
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
  /** The value that the Detail slider gives Rounding on automatic. */
  const rounding = $derived(options.rounding ?? autoRounding(options.detail));
  const filters = $derived(FILTERS.filter((f) => f.tab === 'preparation'));

  /** A clean-up strength in plain words: a percentage, or off. */
  const cleanupValue = (s: number) => (s > 0 ? percent(s) : t('pre.cleanup.off'));

  /** What the automatic clean-up decided for this image, and why (research 14 §8). */
  const automaticCleanup = (c: CleanupReport) =>
    t('pre.cleanup.automatic', {
      value: cleanupValue(c.automaticStrength),
      reason: t(`pre.cleanup.reason.${c.reason}`),
    });

  /** Opens a section (its most useful view) or, with `''`, closes the open one. */
  function select(value: string) {
    const f = FILTERS.find((x) => x.id === value);
    selected = f?.id ?? null;
    view = f ? f.view : 'original';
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
      case 'downscale': {
        const choice = sizeChoice(options);
        if (reduced && choice !== 'auto' && choice !== 'full')
          return t('pre.downscale.status.chosen', { ratio: t(`pre.downscale.choices.${choice}.label`) });
        return t(reduced ? 'pre.downscale.status.reduced' : 'pre.downscale.status.full');
      }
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
        if (!isOn(options, 'cleanup')) return t('pre.off');
        if (pre.cleanStrength === null) return automaticCleanup(r.cleanup);
        return t(`pre.cleanup.status.${cleanupLevel(r.cleanup.changed, r.cleanup.meanChange)}`);
      default:
        return '';
    }
  }

  /** The explanation of a view, for the Technical details (the pre-processing views). */
  const VIEW_DETAILS = ['original', 'analyzed', 'blocks', 'noise', 'pixelArt', 'cleaned', 'removed'] as const;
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

<div class="flex flex-col gap-4 p-4" aria-busy={loading} data-tab="preparation">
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
        <StepSection
          id={f.id}
          {name}
          {open}
          {stale}
          dimmed={skipped}
          status={skipped ? t('pre.notUsedInPixelArt') : status(f.id)}
          manual={isManual(options, f.id)}
          toggle={f.role === 'optional'
            ? {
                checked: isOn(options, f.id),
                label: f.id === 'pixelArt' ? t('pre.pixelArt.detect') : t('pre.toggle', { name }),
                disabled: skipped,
                onChange: (on: boolean) => setOn(options, f.id, on),
              }
            : null}
          alwaysOn={f.role === 'optional' ? null : t(`pre.${f.id}.why` as 'pre.input.why')}
        >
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
          {:else if r && f.id === 'downscale'}
            {#if pixel}
              <p class="text-xs" data-size-pixel-art>{t('pre.downscale.notUsedInPixelArt')}</p>
            {:else}
              <div class="flex flex-col gap-2" data-size-choices>
                <span id="size-label" class="text-sm">{t('pre.downscale.choice')}</span>
                <RadioGroup.Root
                  aria-labelledby="size-label"
                  class="gap-1.5"
                  value={sizeChoice(options)}
                  onValueChange={(v) => {
                    const c = SIZE_CHOICES.find((x) => x.id === v);
                    if (c) options.sizeRatio = c.ratio;
                  }}
                >
                  {#each SIZE_CHOICES as c (c.id)}
                    {@const disabled = sizeTooSmall(c.id, r.sourceWidth, r.sourceHeight)}
                    <div
                      class="flex items-baseline gap-2 {disabled ? 'opacity-50' : ''}"
                      title={disabled ? t('pre.downscale.tooSmall') : undefined}
                    >
                      <RadioGroup.Item value={c.id} id="size-{c.id}" {disabled} class="translate-y-0.5" />
                      <Label for="size-{c.id}" class="shrink-0 font-normal">
                        {t(`pre.downscale.choices.${c.id}.label`)}
                      </Label>
                      <span class="text-xs text-muted-foreground">{t(`pre.downscale.choices.${c.id}.hint`)}</span>
                    </div>
                  {/each}
                </RadioGroup.Root>
              </div>
            {/if}
          {:else if r && f.id === 'noise'}
            <div class="flex flex-col gap-2">
              {@render setting('noise-scale', t('pre.noise.scale'), factor(pre.noiseScale ?? AUTO_VALUES.noiseScale), {
                manual: pre.noiseScale !== null,
                value: factor(AUTO_VALUES.noiseScale),
                reset: () => (options.preprocessing.noiseScale = null),
              })}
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
            {@const auto = r.cleanup.automaticStrength}
            <div class="flex flex-col gap-2">
              {@render setting('cleanStrength', t('pre.cleanup.strength'), cleanupValue(pre.cleanStrength ?? auto), {
                manual: pre.cleanStrength !== null,
                value: cleanupValue(auto),
                reset: () => (options.preprocessing.cleanStrength = null),
              })}
              <Slider
                id="cleanStrength"
                label={t('pre.cleanup.strength')}
                type="single"
                min={0}
                max={1}
                step={0.05}
                value={pre.cleanStrength ?? auto}
                onValueChange={(v) => {
                  if (v !== (pre.cleanStrength ?? auto)) options.preprocessing.cleanStrength = v;
                }}
              />
              <p class="text-xs text-muted-foreground" data-cleanup-auto>{automaticCleanup(r.cleanup)}</p>
            </div>
          {/if}

          <ViewControls view={f.view} {info} {error} bind:opacity bind:dim />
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
                  [t('pre.input.small'), r.small ? t('common.yes') : t('common.no')],
                  [t('pre.input.transparent'), r.transparent ? t('common.yes') : t('common.no')],
                ])}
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
                <p>{t('pre.downscale.sizes')}</p>
                {@render facts(
                  SIZE_CHOICES.filter((c) => !sizeTooSmall(c.id, r.sourceWidth, r.sourceHeight)).map(
                    (c): [string, string] => {
                      const [w, h] = sizeAnalyzed(options, c.id, r.sourceWidth, r.sourceHeight);
                      return [t(`pre.downscale.choices.${c.id}.label`), `${w}×${h}`];
                    },
                  ),
                )}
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
                  [t('pre.cleanup.noiseMid'), t('pre.noise.codes', { value: decimal(r.cleanup.noiseMid, 1) })],
                  [t('pre.cleanup.noiseFar'), t('pre.noise.codes', { value: decimal(r.cleanup.noiseFar, 1) })],
                  [t('pre.cleanup.noiseClipped'), t('pre.noise.codes', { value: decimal(r.cleanup.noiseClipped, 1) })],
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
        </StepSection>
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
    <Label for="show-technical-preprocessing" class="text-xs font-normal text-muted-foreground">{t('tech.show')}</Label>
    <Switch
      id="show-technical-preprocessing"
      checked={prefs.technical}
      onCheckedChange={(on) => (prefs.technical = on)}
    />
  </div>
</div>
