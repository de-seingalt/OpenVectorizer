<script lang="ts">
  // Expert › Raster › Edges, Shapes, Zones and Overview (docs/UI.md §3.2, §8, §9): the scripts
  // that read the raster, in pipeline order, one section each, with its switch (or an "always on"
  // mark) and a status in plain words; opened, its 1–3 settings and its one view. The Overview tab
  // has no section: the relevant guides of every script over the processed image, each script
  // shown or hidden. Figures and explanations are in Technical details.
  import { Eye, EyeOff, Loader2 } from '@lucide/svelte';
  import AutoReset from '$lib/components/AutoReset.svelte';
  import StepSection from '$lib/components/StepSection.svelte';
  import TechDetails from '$lib/components/TechDetails.svelte';
  import ViewControls from '$lib/components/ViewControls.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Badge } from '$lib/components/ui/badge';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import { Separator } from '$lib/components/ui/separator';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import {
    AUTO_VALUES,
    DEFAULT_OPTIONS,
    DEFAULT_ZONE_SETTINGS,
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
    OVERVIEW_MAPS,
    type FilterId,
    type OverviewMap,
    type RasterTab,
    type ShapeKind,
    type View,
  } from '$lib/filters';
  import { NOT_KEPT_COLOR, SHARPNESS_GRADIENT, SHARPNESS_RANGE, UNMEASURED_COLOR } from '$lib/analysis';
  import { GUIDE_COLORS } from '$lib/guides';
  import { decimal, percent, t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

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
    hiddenScripts = $bindable(),
    overviewMap = $bindable(null),
    selectedGuide = $bindable(null),
    zoneSettings = $bindable(),
    loading = false,
    error = null,
  }: {
    /** The raster tab shown (not Preparation). */
    tab: Exclude<RasterTab, 'preparation'>;
    options: Options;
    report?: ReportResult | null;
    /** The section open; `null`: none (in the Overview tab, always none). */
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
    /** Scripts hidden in the overview. */
    hiddenScripts: Partial<Record<(typeof SCRIPTS)[number], boolean>>;
    /** The map shown under the guides in the overview; `null`: the processed image. */
    overviewMap?: OverviewMap | null;
    selectedGuide?: GuideItem | null;
    zoneSettings: ZoneSettings;
    /** A map or the summary is being computed (shown after a short delay by the caller). */
    loading?: boolean;
    error?: string | null;
  } = $props();

  // (Absent values arrive as `undefined` from the engine, `null` in the generated types.)
  const r = $derived(report?.report ?? null);
  const info = $derived(layerResult && layerResult.info.kind === view ? layerResult.info : null);
  const det = $derived(options.detection);
  const mb = (bytes: number) => decimal(bytes / (1024 * 1024), 1);
  /** A value with a sensible number of decimals. */
  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  /** "median · max" of a spread, or a dash. */
  const medMax = (sp: { median: number; max: number } | null | undefined) =>
    sp ? `${num(sp.median)} · ${num(sp.max)}` : '–';
  const factor = (v: number) => `×${decimal(v, v === Math.round(v) ? 0 : 2)}`;
  /** The results on screen are the previous ones while newer ones are computed. */
  const stale = $derived(loading && r !== null);

  const kindCount = (k: ShapeKind) => r?.shapes.find((c) => c.kind === k);
  const shapesKept = $derived(r?.shapes.filter((c) => c.kind !== 'junction').reduce((s, c) => s + c.kept, 0) ?? 0);
  const shapesDetected = $derived(
    r?.shapes.filter((c) => c.kind !== 'junction').reduce((s, c) => s + c.detected, 0) ?? 0,
  );

  /** The image is traced as pixel art (its own pipeline: the other detections are skipped). */
  const pixel = $derived(r?.pixelArt ?? null);
  const filters = $derived(FILTERS.filter((f) => f.tab === tab && (!f.pixelArtOnly || pixel !== null)));

  /** Opens a section (its one view) or, with `''`, closes the open one. */
  function select(value: string) {
    const f = FILTERS.find((x) => x.id === value);
    selected = f?.id ?? null;
    view = f ? f.view : tab === 'overview' ? 'guides' : 'original';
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
  /** The scripts of the image: the grid alone for pixel art, the others otherwise. */
  const scripts = $derived(SCRIPTS.filter((x) => (x === 'grid') === (pixel !== null)));
  /** The maps the overview offers (those of the stages pixel art skips left out), and the view of the one shown. */
  const overviewMaps = $derived(
    OVERVIEW_MAPS.filter((m) => !(pixel !== null && FILTERS.find((f) => f.id === m)?.skippedInPixelArt)),
  );
  const mapView = $derived(overviewMap ? (FILTERS.find((f) => f.id === overviewMap)?.view ?? null) : null);
  const shownInOverview = $derived(scripts.filter((x) => !hiddenScripts[x]).reduce((s, x) => s + retained(x).kept, 0));

  // Keep the open section in sight.
  let list = $state<HTMLElement>();
  $effect(() => {
    const id = selected;
    const card = list?.querySelector(`[data-filter="${id}"]`);
    if (card && 'scrollIntoView' in card) requestAnimationFrame(() => card.scrollIntoView({ block: 'nearest' }));
  });

  /**
   * Which image a section's analysis reads (docs/UI.md §9.3): every analysis after the clean-up
   * reads the prepared image (the linear chain); the zones read their own input setting.
   */
  function readsOf(id: FilterId): 'beforeCleanup' | 'prepared' | null {
    switch (id) {
      case 'edges':
      case 'thresholds':
      case 'busy':
      case 'shapes':
      case 'strokes':
      case 'salient':
      case 'smooth':
        return 'prepared';
      case 'zones':
        return zoneSettings.image === 'preprocessed' ? 'prepared' : 'beforeCleanup';
      default:
        return null;
    }
  }

  /** The status of a script in plain words, shown under its name. */
  function status(id: FilterId): string {
    if (!r) return '';
    switch (id) {
      case 'grid':
        return pixel ? t('det.grid.headline', { columns: pixel.grid.columns, rows: pixel.grid.rows }) : '';
      case 'edges':
        return t('det.edges.status', { count: r.edges.chains });
      case 'thresholds':
        if (!det.edges.localThresholds) return t('pre.off');
        return t(r.jpeg ? 'det.thresholds.status.active' : 'det.thresholds.status.idle');
      case 'strokes':
        return det.strokes ? t('det.strokes.status', { strokes: r.edges.ridges, spots: r.edges.blobs }) : t('pre.off');
      case 'shapes':
        return det.shapes.enabled ? t('det.shapes.status', { count: shapesKept }) : t('pre.off');
      case 'salient': {
        const sal = info?.kind === 'salient' ? info.salient : null;
        return sal ? t('det.salient.status', { count: sal.zones }) : t('det.viewOnly');
      }
      case 'smooth': {
        const sm = info?.kind === 'smooth' ? info.smooth : null;
        return sm
          ? t('det.smooth.status', { count: sm.gradients, share: percent(sm.gradientShare) })
          : t('det.viewOnly');
      }
      case 'busy':
      case 'zones':
        return t('det.viewOnly');
      default:
        return '';
    }
  }

  function setKind(k: ShapeKind, on: boolean) {
    options.detection.shapes = {
      ...det.shapes,
      kinds: { ...det.shapes.kinds, [k]: on },
    };
  }

  const FACTORS = [
    'length',
    'contrast',
    'persistence',
    'texture',
    'sharpness',
    'scale',
    'significance',
    'isolation',
  ] as const;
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

{#snippet setting(id: string, label: string, value: string, a: { manual: boolean; value: string; reset: () => void })}
  <div class="flex items-center justify-between gap-2">
    <Label for={id}>{label}</Label>
    <span class="flex items-center gap-1.5">
      {#if value}<span class="text-xs text-muted-foreground tabular-nums">{value}</span>{/if}
      <AutoReset quiet manual={a.manual} value={a.value} setting={label} onReset={a.reset} />
    </span>
  </div>
{/snippet}

{#snippet help(text: string)}
  <p class="text-xs text-muted-foreground">{text}</p>
{/snippet}

{#snippet ends(labels: string[])}
  <div class="flex justify-between text-xs text-muted-foreground">
    {#each labels as l (l)}<span>{l}</span>{/each}
  </div>
{/snippet}

{#snippet relevanceSlider(script: (typeof SCRIPTS)[number])}
  {@const i = SCRIPTS.indexOf(script)}
  {@const n = retained(script)}
  <div class="flex flex-col gap-2" data-relevance={script}>
    {@render setting('min-relevance-' + script, t('det.minRelevance'), percent(minOf(i)), {
      manual: minRelevance[i] !== null,
      value: percent(autoMin(i)),
      reset: () => setMin(i, null),
    })}
    <Slider
      id="min-relevance-{script}"
      label={t('det.minRelevance')}
      type="single"
      min={0}
      max={1}
      step={0.05}
      value={minOf(i)}
      onValueChange={(v) => {
        // (The slider reports the automatic value rounded to its step when it appears: not a change.)
        if (Math.abs(v - minOf(i)) > 0.01) setMin(i, v);
      }}
    />
    <p class="text-xs text-muted-foreground tabular-nums">
      {t('det.retained', { kept: int(n.kept), all: int(n.all) })}
    </p>
  </div>
{/snippet}

{#snippet inputSettings(
  id: string,
  image: 'original' | 'preprocessed' | null,
  blur: number,
  defaults: { image?: string; blur: number },
  set: (image: 'original' | 'preprocessed' | null, blur: number) => void,
)}
  <div class="flex flex-col gap-2 text-foreground" data-input={id}>
    <div class="flex items-center justify-between gap-2">
      <span id="{id}-image-label" class="text-xs font-medium">
        {image === null ? t('det.input.title') : t('det.input.image')}
      </span>
      <AutoReset
        quiet
        manual={(image !== null && image !== defaults.image) || blur !== defaults.blur}
        value={image === null ? `${decimal(defaults.blur, 2)} px` : t(`det.input.${defaults.image as 'original'}`)}
        setting={t('det.input.title')}
        onReset={() => set(image === null ? null : (defaults.image as 'original'), defaults.blur)}
      />
    </div>
    {#if image !== null}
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
    {/if}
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

{#snippet sharpnessLegend()}
  <!-- The edges are colored by their sharpness (σ_b); those not kept stay gray. -->
  <div class="flex flex-col gap-1 text-xs" data-legend="sharpness">
    <p class="font-medium">{t('det.sharpness.caption')}</p>
    <div class="h-2 rounded-sm" style:background={SHARPNESS_GRADIENT} aria-hidden="true"></div>
    <div class="flex justify-between text-muted-foreground">
      <span>{t('det.sharpness.sharp')}</span>
      <span>{t('det.sharpness.blurred')}</span>
    </div>
    <div class="flex flex-wrap gap-x-4 gap-y-1">
      <span class="flex items-center gap-1.5">
        <span class="h-0 w-4 border-t-2 border-dashed" style:border-color={NOT_KEPT_COLOR} aria-hidden="true"></span>
        {t('det.sharpness.notKept')}
      </span>
      <span class="flex items-center gap-1.5">
        <span class="h-1 w-4 rounded-sm border border-black/60" style:background={UNMEASURED_COLOR} aria-hidden="true"
        ></span>
        {t('det.sharpness.notMeasured')}
      </span>
    </div>
  </div>
{/snippet}

{#snippet guideDetails()}
  {#if selectedGuide}
    {@const g = selectedGuide}
    <div class="flex flex-col gap-1 rounded-md border p-2 text-xs" aria-live="polite" data-selected-guide={g.kind}>
      <p class="font-medium">
        {t(`det.kind.${g.kind}`)} · {t('det.relevance', { value: percent(g.relevance) })}
        {#if !g.meaningful}
          <Badge variant="outline" class="ml-1">{t('det.notMeaningful')}</Badge>
        {:else if g.relevance < minOf(SCRIPTS.indexOf(g.script))}
          <Badge variant="outline" class="ml-1">{t('det.dropped')}</Badge>
        {/if}
      </p>
      <TechDetails>
        <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
          {#each FACTORS as k (k)}
            {@const v = g.factors[k]}
            {#if v != null}{@render row(t(`det.factor.${k}`), percent(v), t(`det.factorHint.${k}`))}{/if}
          {/each}
          {@render row(t('det.length'), `${decimal(g.length, 1)} px`)}
          {#if g.significance > 0}{@render row(t('det.significance'), decimal(g.significance, 1))}{/if}
          {@render row(t('det.position'), `${Math.round(g.x)}, ${Math.round(g.y)}`)}
          {@render row(t('det.used'), g.used ? t('common.yes') : t('common.no'), t('det.usedHint'))}
        </dl>
      </TechDetails>
    </div>
  {:else}
    <p class="text-xs text-muted-foreground">{t('det.clickHint')}</p>
  {/if}
{/snippet}

{#snippet viewTech()}
  <p>{t(`pre.views.${view}.hint`, { gain: info?.gain ?? 8, global: info ? num(info.min) : '1' })}</p>
  {#if layerResult && info}
    <p class="tabular-nums">
      {t('pre.cost', {
        ms: Math.round(layerResult.ms),
        width: info.width,
        height: info.height,
        memory: mb(layerResult.memory),
      })}
    </p>
    {#if info.encoding === 'heat' && (info.kind === 'edges' || info.kind === 'blur' || info.kind === 'busy' || info.kind === 'thresholds')}
      <p>{t(`pre.unit.${info.kind}`)}</p>
    {/if}
  {/if}
{/snippet}

<div class="flex flex-col gap-4 p-4" aria-busy={loading} data-tab={tab}>
  <div class="flex items-start justify-between gap-2">
    <p class="text-xs text-muted-foreground">{t(`expert.intro.${tab}`)}</p>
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

  <!-- Overview: the relevant guides of every script, each shown or hidden. -->
  {#if tab === 'overview' && r}
    <div class="flex flex-col gap-3 rounded-lg border border-primary/60 p-3 text-xs" data-filter="overview">
      <p class="flex flex-col">
        <span class="text-sm font-medium">{t('det.overview')}</span>
        <span class="text-muted-foreground" data-status>{t('det.overviewStatus', { count: shownInOverview })}</span>
      </p>
      {#if pixel}<p>{t('det.pixelArt')}</p>{/if}
      <ul class="flex flex-col gap-1" aria-label={t('det.scripts')}>
        {#each scripts as x (x)}
          {@const name = t(`det.script.${x}`)}
          <li class="flex items-center gap-2" data-overview-script={x}>
            <Button
              variant="ghost"
              size="icon-xs"
              aria-pressed={!hiddenScripts[x]}
              aria-label={t('det.showScript', { name })}
              onclick={() => (hiddenScripts = { ...hiddenScripts, [x]: !hiddenScripts[x] })}
            >
              {#if !hiddenScripts[x]}<Eye />{:else}<EyeOff />{/if}
            </Button>
            <span class="flex-1" class:text-muted-foreground={hiddenScripts[x]}>{name}</span>
            <span class="text-muted-foreground tabular-nums">{int(retained(x).kept)}</span>
          </li>
        {/each}
      </ul>
      <p class="text-muted-foreground">{t('det.overviewMaps')}</p>
      <ul class="flex flex-col gap-1" aria-label={t('det.overviewMaps')}>
        {#each overviewMaps as m (m)}
          {@const name = t(`pre.${m}.name` as 'pre.zones.name')}
          <li class="flex items-center gap-2" data-overview-map={m}>
            <Button
              variant="ghost"
              size="icon-xs"
              aria-pressed={overviewMap === m}
              aria-label={t('det.showMap', { name })}
              onclick={() => (overviewMap = overviewMap === m ? null : m)}
            >
              {#if overviewMap === m}<Eye />{:else}<EyeOff />{/if}
            </Button>
            <span class="flex-1" class:text-muted-foreground={overviewMap !== m}>{name}</span>
          </li>
        {/each}
      </ul>
      {#if mapView}
        <ViewControls
          view={mapView}
          info={layerResult?.info.kind === mapView ? layerResult.info : null}
          {error}
          bind:opacity
          bind:dim
        />
      {/if}
      {@render guideDetails()}
      <TechDetails>
        <p>{t('det.overviewHint')}</p>
        <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">
          {#each scripts as x (x)}
            {@const n = retained(x)}
            {@render row(t(`det.script.${x}`), `${int(n.kept)} / ${int(n.all)}`)}
          {/each}
        </dl>
      </TechDetails>
    </div>
  {/if}

  <!-- Scripts, in pipeline order: one open at a time; its header closes it (back to the overview). -->
  <section aria-label={t('det.scripts')} bind:this={list} hidden={tab === 'overview'}>
    <Accordion.Root type="single" value={selected ?? ''} onValueChange={select} class="gap-2">
      {#each filters as f (f.id)}
        {@const open = selected === f.id}
        {@const name = t(`pre.${f.id}.name` as 'pre.edges.name')}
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
                label: t('pre.toggle', { name }),
                disabled: skipped,
                onChange: (on: boolean) => setOn(options, f.id, on),
              }
            : null}
          alwaysOn={f.role === 'required' ? t(`pre.${f.id}.why` as 'pre.edges.why') : null}
        >
          {@render help(t(`det.${f.id}.help` as 'det.edges.help'))}
          {@const reads = skipped ? null : readsOf(f.id)}
          {#if reads}
            <p class="text-xs text-muted-foreground" data-reads={reads}>{t(`det.reads.${reads}`)}</p>
          {/if}
          {#if skipped}
            <p class="text-xs font-medium" data-not-used>{t('pre.notUsedInPixelArt')}</p>
          {/if}

          {#if r && f.id === 'edges'}
            <div class="flex flex-col gap-2">
              {@render setting(
                'edge-threshold',
                t('det.edges.threshold'),
                factor(det.edges.threshold ?? AUTO_VALUES.edgeThreshold),
                {
                  manual: det.edges.threshold !== null,
                  value: factor(AUTO_VALUES.edgeThreshold),
                  reset: () => (options.detection.edges.threshold = null),
                },
              )}
              <Slider
                id="edge-threshold"
                label={t('det.edges.threshold')}
                type="single"
                min={-2}
                max={2}
                step={0.25}
                value={factorToSlider(det.edges.threshold ?? AUTO_VALUES.edgeThreshold)}
                onValueChange={(v) => {
                  const x = sliderToFactor(v);
                  if (x !== (det.edges.threshold ?? AUTO_VALUES.edgeThreshold)) options.detection.edges.threshold = x;
                }}
              />
              {@render ends([t('det.edges.more'), t('det.edges.fewer')])}
            </div>
            {@render relevanceSlider('edges')}
          {:else if r && f.id === 'shapes'}
            <table class="w-full text-xs" aria-label={t('pre.shapes.kinds')}>
              <thead>
                <tr class="text-muted-foreground">
                  <th class="w-6 font-normal"><span class="sr-only">{t('pre.shapes.show')}</span></th>
                  <th class="text-left font-normal">{t('pre.shapes.kind')}</th>
                  <th class="w-10 text-right font-normal">{t('pre.shapes.use')}</th>
                </tr>
              </thead>
              <tbody>
                {#each SHAPE_KINDS as k (k)}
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
            {@render relevanceSlider('shapes')}
          {:else if r && f.id === 'strokes'}
            {@render relevanceSlider('strokes')}
          {:else if f.id === 'zones'}
            {#each [{ key: 'hueTolerance', min: 5, max: 90, step: 1, show: (v: number) => `${Math.round(v)}°` }, { key: 'minArea', min: 0, max: 2000, step: 16, show: (v: number) => `${int(v)} px` }] as const as s (s.key)}
              <div class="flex flex-col gap-2">
                {@render setting('zones-' + s.key, t(`pre.zones.${s.key}`), s.show(zoneSettings[s.key]), {
                  manual: zoneSettings[s.key] !== DEFAULT_ZONE_SETTINGS[s.key],
                  value: s.show(DEFAULT_ZONE_SETTINGS[s.key]),
                  reset: () => (zoneSettings = { ...zoneSettings, [s.key]: DEFAULT_ZONE_SETTINGS[s.key] }),
                })}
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

          {#if f.id === 'edges' && !skipped}{@render sharpnessLegend()}{/if}
          <ViewControls view={f.view} {info} {error} bind:opacity bind:dim />
          {#if f.script && f.id !== 'grid'}{@render guideDetails()}{/if}
          {#if isManual(options, f.id)}
            <Button variant="ghost" size="sm" class="self-start" onclick={() => resetFilter(options, f.id)}>
              {t('pre.reset')}
            </Button>
          {/if}

          {#if r}
            <TechDetails>
              <p>{t(`pre.${f.id}.description` as 'pre.edges.description')}</p>
              {#if f.id === 'edges'}
                {@render facts([
                  [t('pre.edges.points'), `${int(r.edges.points)} / ${int(r.edges.candidates)}`],
                  [t('pre.edges.chains'), int(r.edges.chains)],
                  [t('pre.input.sigma0'), `${decimal(r.sigma0, 1)} px`],
                  ...(r.edges.strength
                    ? [
                        [
                          t('pre.edges.strength'),
                          `${num(r.edges.strength.median)} (p90 ${num(r.edges.strength.p90)})`,
                        ] as [string, string],
                      ]
                    : []),
                  [t('pre.edges.thresholds'), factor(r.edges.thresholdScale)],
                  [t('pre.edges.levels'), `${num(r.edges.tLow)} · ${num(r.edges.tHigh)}`],
                  [t('pre.edges.skipped'), percent(r.edges.skipped)],
                  [t('pre.edges.flags'), `${int(r.edges.crowded)} · ${int(r.edges.fallback)}`],
                ])}
                <p>{t('pre.edges.hint')}</p>
                {@render inputSettings(
                  'edges',
                  null,
                  det.edges.input.blur,
                  DEFAULT_OPTIONS.detection.edges.input,
                  (_, blur) => (options.detection.edges.input = { blur }),
                )}
                <p>{t('det.input.edgesHint')}</p>
                <p class="font-medium text-foreground">{t('det.sharpness.caption')}</p>
                {@render facts([
                  [
                    t('det.sharpness.median'),
                    r.blur ? `${decimal(r.blur.median, 2)} px (p90 ${decimal(r.blur.p90, 2)})` : '–',
                  ],
                  [t('det.sharpness.range'), r.blur ? `${decimal(r.blur.min, 2)}–${decimal(r.blur.max, 2)} px` : '–'],
                  [t('det.sharpness.measured'), percent(r.blurMeasured)],
                  [
                    t('det.sharpness.scale'),
                    `${decimal(SHARPNESS_RANGE[0], 1)} px → ≥ ${decimal(SHARPNESS_RANGE[1], 1)} px`,
                  ],
                ])}
                <p>{t('det.sharpness.hint')}</p>
                {#if guideSet && guideSet.omitted[0]! > 0}
                  <p>{t('det.omitted', { count: int(guideSet.omitted[0]!) })}</p>
                {/if}
              {:else if f.id === 'thresholds'}
                {@render facts([
                  [t('pre.thresholds.raised'), int(r.edges.raisedTiles)],
                  [t('pre.edges.thresholds'), factor(r.edges.thresholdScale)],
                ])}
              {:else if f.id === 'strokes'}
                {@render facts([
                  [
                    t('pre.strokes.ridges'),
                    `${int(r.edges.ridges)} (${int(r.edges.ridgePoints)} ${t('pre.strokes.points')})`,
                  ],
                  [t('pre.strokes.perMp'), decimal(r.features.strokes, 1)],
                  [t('pre.strokes.flanks'), int(r.edges.strokeFlanks)],
                  ...(r.edges.strokeWidth
                    ? [
                        [
                          t('pre.strokes.width'),
                          `${decimal(r.edges.strokeWidth.median, 2)} px (p90 ${decimal(r.edges.strokeWidth.p90, 2)})`,
                        ] as [string, string],
                      ]
                    : []),
                  [t('pre.strokes.blobs'), int(r.edges.blobs)],
                  ...(r.edges.spotRadius
                    ? [
                        [
                          t('pre.strokes.radius'),
                          `${decimal(r.edges.spotRadius.median, 1)} px (${decimal(r.edges.spotRadius.min, 1)}–${decimal(r.edges.spotRadius.max, 1)})`,
                        ] as [string, string],
                      ]
                    : []),
                ])}
              {:else if f.id === 'shapes'}
                {@render facts([
                  [t('pre.shapes.counts'), `${int(shapesKept)} / ${int(shapesDetected)}`],
                  ...SHAPE_KINDS.map((k): [string, string] => {
                    const c = kindCount(k);
                    return [t(`guides.kind.${k}`), c ? `${int(c.kept)} / ${int(c.detected)}` : '—'];
                  }),
                ])}
                <p>{t('pre.shapes.countsHint')}</p>
                <div class="flex flex-col gap-2 text-foreground">
                  {@render setting(
                    'min-significance',
                    t('pre.shapes.minSignificance'),
                    decimal(det.shapes.minSignificance, 0),
                    {
                      manual: det.shapes.minSignificance !== 0,
                      value: '0',
                      reset: () => (options.detection.shapes = { ...det.shapes, minSignificance: 0 }),
                    },
                  )}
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
              {:else if f.id === 'busy'}
                {@render facts([
                  [t('pre.busy.tiles', { tile: r.busy.tile }), `${int(r.busy.busyTiles)} / ${int(r.busy.tiles)}`],
                  [t('pre.busy.share'), percent(r.features.busy)],
                  [t('pre.busy.max'), decimal(r.busy.max, 2)],
                ])}
              {:else if f.id === 'grid' && pixel}
                {@render facts([
                  [
                    t('pre.pixelArt.cell'),
                    `${decimal(pixel.grid.spec.cellWidth, 2)} × ${decimal(pixel.grid.spec.cellHeight, 2)} px`,
                  ],
                  [t('pre.pixelArt.quality'), percent(pixel.grid.quality)],
                ])}
              {:else if f.id === 'salient' && info?.salient}
                {@const sal = info.salient}
                {@render facts([
                  [t('pre.salient.zones'), int(sal.zones)],
                  [t('pre.salient.textures'), int(sal.textures)],
                  [t('pre.salient.share'), percent(sal.share)],
                  [t('pre.salient.contrast'), medMax(sal.contrast)],
                ])}
                <p>{t('pre.salient.contrastHint')}</p>
              {:else if f.id === 'smooth' && info?.smooth}
                {@const sm = info.smooth}
                {@render facts([
                  [t('pre.smooth.gradients'), int(sm.gradients)],
                  [t('pre.smooth.gradientShare'), percent(sm.gradientShare)],
                  [t('pre.smooth.flat'), int(sm.flat)],
                  [t('pre.smooth.flatShare'), percent(sm.flatShare)],
                  [t('pre.smooth.slope'), medMax(sm.slope)],
                  [t('pre.smooth.span'), medMax(sm.span)],
                ])}
                <p>{t('pre.smooth.hint')}</p>
              {:else if f.id === 'zones'}
                {@render facts([[t('pre.zones.colorfulness'), decimal(r.colorfulness, 1)]])}
                <p>{t('pre.zones.colorfulnessHint')}</p>
                {@render inputSettings(
                  'zones',
                  zoneSettings.image,
                  zoneSettings.blur,
                  DEFAULT_ZONE_SETTINGS,
                  (image, blur) => (zoneSettings = { ...zoneSettings, image: image ?? 'preprocessed', blur }),
                )}
                <div class="flex flex-col gap-2 text-foreground">
                  {@render setting('zones-grayChroma', t('pre.zones.grayChroma'), decimal(zoneSettings.grayChroma, 3), {
                    manual: zoneSettings.grayChroma !== DEFAULT_ZONE_SETTINGS.grayChroma,
                    value: decimal(DEFAULT_ZONE_SETTINGS.grayChroma, 3),
                    reset: () => (zoneSettings = { ...zoneSettings, grayChroma: DEFAULT_ZONE_SETTINGS.grayChroma }),
                  })}
                  <Slider
                    id="zones-grayChroma"
                    label={t('pre.zones.grayChroma')}
                    type="single"
                    min={0}
                    max={0.15}
                    step={0.005}
                    value={zoneSettings.grayChroma}
                    onValueChange={(v) => {
                      if (v !== zoneSettings.grayChroma) zoneSettings = { ...zoneSettings, grayChroma: v };
                    }}
                  />
                </div>
              {/if}
              {#if f.role === 'required'}
                <p>{t('pre.alwaysOn', { why: t(`pre.${f.id}.why` as 'pre.edges.why') })}</p>
              {/if}
              {@render viewTech()}
            </TechDetails>
          {/if}
        </StepSection>
      {/each}
    </Accordion.Root>
  </section>

  <Separator />
  <div class="flex items-center justify-between gap-3">
    <Label for="show-technical-{tab}" class="text-xs font-normal text-muted-foreground">{t('tech.show')}</Label>
    <Switch id="show-technical-{tab}" checked={prefs.technical} onCheckedChange={(on) => (prefs.technical = on)} />
  </div>
</div>
