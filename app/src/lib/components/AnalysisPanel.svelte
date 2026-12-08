<script lang="ts">
  // Analysis tab (docs/UI.md, step 1): what the raster analysis measured, and which of its maps
  // the viewer draws over the image.
  import { Loader2 } from '@lucide/svelte';
  import { Badge } from '$lib/components/ui/badge';
  import { Label } from '$lib/components/ui/label';
  import * as RadioGroup from '$lib/components/ui/radio-group';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import { CLASS_COLORS, HEAT_GRADIENT, LAYERS, heatValue, type LayerChoice } from '$lib/analysis';
  import type { LayerResult, ReportResult } from '$lib/engine';
  import { decimal, percent, t } from '$lib/i18n';

  let {
    report = null,
    layer = $bindable('original'),
    opacity = $bindable(1),
    dim = $bindable(false),
    layerResult = null,
    loading = false,
    error = null,
  }: {
    report?: ReportResult | null;
    layer?: LayerChoice;
    opacity?: number;
    dim?: boolean;
    /** The map shown (its description and cost), when it is not the original. */
    layerResult?: Omit<LayerResult, 'data'> | null;
    /** A map or the summary is being computed (shown after a short delay by the caller). */
    loading?: boolean;
    error?: string | null;
  } = $props();

  // (Absent values arrive as `undefined` from the engine, `null` in the generated types.)
  const r = $derived(report?.report ?? null);
  const info = $derived(layerResult && layerResult.info.kind === layer ? layerResult.info : null);
  const mb = (bytes: number) => decimal(bytes / (1024 * 1024), 1);
  /** A value with a sensible number of decimals. */
  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  /** The summary on screen is the previous one while a newer one is computed. */
  const stale = $derived(loading && r !== null);
  const reduced = $derived(r !== null && (r.width !== r.sourceWidth || r.height !== r.sourceHeight));

  /** Stages of step 1 (raster analysis and clean-up), then the others of the session. */
  const stepOne = (stage: string) => /^(analysis|edges|denoise)/.test(stage);
  const timings = $derived(r?.timings ?? []);
  const stepOneTotal = $derived(
    timings.filter((x) => stepOne(x.stage) && !x.stage.includes(':')).reduce((s, x) => s + x.ms, 0),
  );
  const total = $derived(timings.filter((x) => !x.stage.includes(':')).reduce((s, x) => s + x.ms, 0));
  /** Each stage of step 1 followed by its parts. */
  const stepOneTimings = $derived(
    timings
      .filter((x) => stepOne(x.stage) && !x.stage.includes(':'))
      .flatMap((x) => [x, ...timings.filter((y) => y.stage.startsWith(`${x.stage}:`))]),
  );
  const channelNames = ['R', 'G', 'B'];
  /** Range of a noise level function over the brightness levels, floor included. */
  const range = (sigmas: number[], floor: number) => {
    const v = sigmas.map((s) => Math.max(s, floor));
    return `${decimal(Math.min(...v), 2)}–${decimal(Math.max(...v), 2)}`;
  };
</script>

<div class="flex flex-col gap-6 p-4" aria-busy={loading}>
  <p class="text-xs text-muted-foreground">{t('analysis.intro')}</p>

  <!-- Layers -->
  <section class="flex flex-col gap-3" aria-labelledby="layers-label">
    <div class="flex items-center justify-between">
      <span id="layers-label" class="text-sm leading-none font-medium">{t('analysis.layers')}</span>
      <!-- Live region, always present so that its changes are announced. -->
      <span class="flex items-center gap-1 text-xs text-muted-foreground" role="status" aria-live="polite">
        {#if loading}
          <Loader2 class="size-3 animate-spin text-primary" aria-hidden="true" />
          {t('analysis.computing')}
        {/if}
      </span>
    </div>
    <RadioGroup.Root
      value={layer}
      onValueChange={(v) => {
        if (v) layer = v as LayerChoice;
      }}
      aria-labelledby="layers-label"
      class="grid grid-cols-1 gap-2 sm:grid-cols-2 md:grid-cols-1"
    >
      {#each LAYERS as k (k)}
        <div class="flex items-center gap-2">
          <RadioGroup.Item value={k} id="layer-{k}" />
          <Label for="layer-{k}" class="text-sm font-normal">{t(`analysis.layer.${k}.label`)}</Label>
        </div>
      {/each}
    </RadioGroup.Root>

    <div id="layer-legend" class="flex flex-col gap-2 rounded-lg border p-3" aria-live="polite">
      <p class="text-xs text-muted-foreground">
        {t(`analysis.layer.${layer}.hint`, {
          gain: info?.gain ?? 8,
          global: info ? num(info.min) : '1',
        })}
      </p>
      {#if info && info.encoding === 'heat'}
        {#if info.counts[0] === 0}
          <p class="text-xs">{t('analysis.legend.empty')}</p>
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
            <p class="text-xs text-muted-foreground">{t(`analysis.unit.${info.kind}` as 'analysis.unit.noise')}</p>
          </div>
        {/if}
      {:else if info && info.encoding === 'classes'}
        <ul class="flex flex-col gap-1 text-xs" data-legend="classes">
          {#each CLASS_COLORS[info.kind] ?? [] as color, i (color)}
            <li class="flex items-center gap-2">
              <span class="size-2.5 shrink-0 rounded-full" style:background={color} aria-hidden="true"></span>
              <span class="flex-1">{t(`analysis.class.${info.kind}.${i}` as 'analysis.class.status.0')}</span>
              <span class="text-muted-foreground tabular-nums">{int(info.counts[i] ?? 0)}</span>
            </li>
          {/each}
        </ul>
      {/if}
      {#if layerResult && info}
        <p class="text-xs text-muted-foreground tabular-nums">
          {t('analysis.cost', {
            ms: Math.round(layerResult.ms),
            width: info.width,
            height: info.height,
            memory: mb(layerResult.memory),
          })}
        </p>
      {/if}
      {#if error}
        <p class="text-xs text-destructive" role="alert">{error}</p>
      {/if}
    </div>

    {#if layer !== 'original'}
      <div class="flex flex-col gap-2">
        <div class="flex items-baseline justify-between">
          <Label for="layer-opacity">{t('analysis.opacity')}</Label>
          <span class="text-xs text-muted-foreground tabular-nums">{percent(opacity)}</span>
        </div>
        <Slider
          id="layer-opacity"
          label={t('analysis.opacity')}
          type="single"
          min={0}
          max={1}
          step={0.05}
          bind:value={opacity}
        />
      </div>
      <div class="flex items-center justify-between gap-3">
        <Label for="layer-dim">{t('analysis.dim')}</Label>
        <Switch id="layer-dim" bind:checked={dim} />
      </div>
    {/if}
  </section>

  <!-- Summary -->
  {#if r}
    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-input"
    >
      <h3 id="summary-input" class="text-sm font-medium">{t('analysis.input.title')}</h3>
      <div class="flex flex-wrap gap-1">
        {#if r.jpeg}<Badge>{t('analysis.input.jpeg')}</Badge>{/if}
        {#if typeof r.pixelArtCell === 'number'}<Badge>
            {t('analysis.input.pixelArt', { cell: r.pixelArtCell })}
          </Badge>{/if}
        {#if r.small}<Badge variant="secondary">{t('analysis.input.small')}</Badge>{/if}
        {#if r.transparent}<Badge variant="secondary">{t('analysis.input.transparent')}</Badge>{/if}
        {#if !r.jpeg && typeof r.pixelArtCell !== 'number' && !r.small && !r.transparent}
          <Badge variant="outline">{t('analysis.input.plain')}</Badge>
        {/if}
      </div>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        <dt class="text-muted-foreground">{t('analysis.input.size')}</dt>
        <dd class="text-right tabular-nums">
          {r.sourceWidth}×{r.sourceHeight}
          {#if reduced}→ {r.width}×{r.height}{/if}
        </dd>
        {#if reduced}
          <dt class="col-span-2 text-muted-foreground">
            {t('analysis.input.reduced', { cap: decimal(r.pixelCap / (1 << 20), 0) })}
          </dt>
        {/if}
        <dt class="text-muted-foreground">{t('analysis.input.jpegScore')}</dt>
        <dd class="text-right tabular-nums">{decimal(r.jpegScore, 2)} / {decimal(r.jpegScoreThreshold, 2)}</dd>
        <dt class="text-muted-foreground">{t('analysis.input.jpegSignificance')}</dt>
        <dd class="text-right tabular-nums">
          {r.jpegSignificance >= 1e6 ? '∞' : decimal(r.jpegSignificance, 1)} / {decimal(r.jpegSignificanceThreshold, 1)}
        </dd>
        <dt class="text-muted-foreground">{t('analysis.input.sigma0')}</dt>
        <dd class="text-right tabular-nums">{decimal(r.sigma0, 1)} px</dd>
      </dl>
      <p class="text-xs text-muted-foreground">{t('analysis.input.jpegHint')}</p>
    </section>

    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-noise"
    >
      <h3 id="summary-noise" class="text-sm font-medium">{t('analysis.noise.title')}</h3>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        {#each r.noise.channels as c, i (i)}
          <dt class="text-muted-foreground">{t('analysis.noise.channel', { channel: channelNames[i] ?? '' })}</dt>
          <dd class="text-right tabular-nums">
            {t('analysis.noise.codes', { value: decimal(c.mean, 2) })}
            {#if c.sigmas.length > 0}
              <span class="text-muted-foreground">
                ({range(c.sigmas, r.noise.floor)})
              </span>
            {/if}
          </dd>
        {/each}
        {#if typeof r.noise.alpha === 'number'}
          <dt class="text-muted-foreground">{t('analysis.noise.alpha')}</dt>
          <dd class="text-right tabular-nums">{t('analysis.noise.codes', { value: decimal(r.noise.alpha, 2) })}</dd>
        {/if}
        <dt class="text-muted-foreground">{t('analysis.noise.floor')}</dt>
        <dd class="text-right tabular-nums">{t('analysis.noise.codes', { value: decimal(r.noise.floor, 1) })}</dd>
        <dt class="text-muted-foreground">{t('analysis.noise.factor', { tile: r.noise.factorTile })}</dt>
        <dd class="text-right tabular-nums">
          {decimal(r.noise.factor.median, 2)}
          <span class="text-muted-foreground">({decimal(r.noise.factor.min, 2)}–{decimal(r.noise.factor.max, 2)})</span>
        </dd>
      </dl>
      <p class="text-xs text-muted-foreground">{t('analysis.noise.hint')}</p>
    </section>

    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-edges"
    >
      <h3 id="summary-edges" class="text-sm font-medium">{t('analysis.edges.title')}</h3>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        <dt class="text-muted-foreground">{t('analysis.edges.points')}</dt>
        <dd class="text-right tabular-nums">{int(r.edges.points)} / {int(r.edges.candidates)}</dd>
        <dt class="text-muted-foreground">{t('analysis.edges.chains')}</dt>
        <dd class="text-right tabular-nums">{int(r.edges.chains)}</dd>
        {#if r.edges.strength}
          <dt class="text-muted-foreground">{t('analysis.edges.strength')}</dt>
          <dd class="text-right tabular-nums">
            {num(r.edges.strength.median)} <span class="text-muted-foreground">(p90 {num(r.edges.strength.p90)})</span>
          </dd>
        {/if}
        {#if r.blur}
          <dt class="text-muted-foreground">{t('analysis.edges.blur')}</dt>
          <dd class="text-right tabular-nums">
            {decimal(r.blur.median, 2)} px <span class="text-muted-foreground">(p90 {decimal(r.blur.p90, 2)})</span>
          </dd>
        {/if}
        <dt class="text-muted-foreground">{t('analysis.edges.thresholds')}</dt>
        <dd class="text-right tabular-nums">×{num(r.edges.thresholdScale)}</dd>
        <dt class="text-muted-foreground">{t('analysis.edges.raised')}</dt>
        <dd class="text-right tabular-nums">{int(r.edges.raisedTiles)}</dd>
        <dt class="text-muted-foreground">{t('analysis.edges.flags')}</dt>
        <dd class="text-right tabular-nums">
          {int(r.edges.strokeFlanks)} · {int(r.edges.crowded)} · {int(r.edges.fallback)}
        </dd>
        <dt class="text-muted-foreground">{t('analysis.edges.ridges')}</dt>
        <dd class="text-right tabular-nums">{int(r.edges.ridges)} · {int(r.edges.blobs)}</dd>
      </dl>
      <p class="text-xs text-muted-foreground">{t('analysis.edges.hint')}</p>
    </section>

    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-cleanup"
    >
      <h3 id="summary-cleanup" class="text-sm font-medium">{t('analysis.cleanup.title')}</h3>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        <dt class="text-muted-foreground">{t('analysis.cleanup.strength')}</dt>
        <dd class="text-right tabular-nums">{percent(r.cleanup.strength)}</dd>
        <dt class="text-muted-foreground">{t('analysis.cleanup.changed')}</dt>
        <dd class="text-right tabular-nums">{percent(r.cleanup.changed)}</dd>
        <dt class="text-muted-foreground">{t('analysis.cleanup.change')}</dt>
        <dd class="text-right tabular-nums">
          {t('analysis.noise.codes', { value: decimal(r.cleanup.meanChange, 1) })}
          <span class="text-muted-foreground">(max {decimal(r.cleanup.maxChange, 0)})</span>
        </dd>
      </dl>
    </section>

    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-busy"
    >
      <h3 id="summary-busy" class="text-sm font-medium">{t('analysis.busy.title')}</h3>
      <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-1 text-xs">
        <dt class="text-muted-foreground">{t('analysis.busy.tiles', { tile: r.busy.tile })}</dt>
        <dd class="text-right tabular-nums">{int(r.busy.busyTiles)} / {int(r.busy.tiles)}</dd>
        <dt class="text-muted-foreground">{t('analysis.busy.max')}</dt>
        <dd class="text-right tabular-nums">{decimal(r.busy.max, 2)}</dd>
      </dl>
      <p class="text-xs text-muted-foreground">{t(r.busy.used ? 'analysis.busy.used' : 'analysis.busy.unused')}</p>
    </section>

    <section
      class="flex flex-col gap-2 transition-opacity"
      class:opacity-50={stale}
      data-stale={stale}
      aria-labelledby="summary-timings"
    >
      <h3 id="summary-timings" class="text-sm font-medium">{t('analysis.timings.title')}</h3>
      {#if total > 0}
        <dl class="grid grid-cols-[1fr_auto] gap-x-3 gap-y-0.5 text-xs tabular-nums">
          {#each stepOneTimings as x (x.stage)}
            <dt class={x.stage.includes(':') ? 'pl-3 text-muted-foreground' : ''}>{x.stage}</dt>
            <dd class="text-right">{decimal(x.ms, 0)} ms</dd>
          {/each}
          <dt class="border-t pt-0.5 font-medium">{t('analysis.timings.stepOne')}</dt>
          <dd class="border-t pt-0.5 text-right font-medium">{decimal(stepOneTotal, 0)} ms</dd>
          <dt class="text-muted-foreground">{t('analysis.timings.session')}</dt>
          <dd class="text-right text-muted-foreground">{decimal(total, 0)} ms</dd>
        </dl>
      {:else}
        <p class="text-xs text-muted-foreground">{t('analysis.timings.none')}</p>
      {/if}
      {#if report}
        <p class="text-xs text-muted-foreground tabular-nums">
          {t('analysis.timings.memory', { memory: mb(report.memory) })}
        </p>
      {/if}
    </section>
  {:else if !error}
    <p class="flex items-center gap-2 text-xs text-muted-foreground" role="status">
      <Loader2 class="size-3 animate-spin" />
      {t('analysis.waiting')}
    </p>
  {/if}
</div>
