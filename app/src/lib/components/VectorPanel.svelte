<script lang="ts">
  // Expert › Vector › Palette, Tracing, Regions and Finishing (docs/UI.md §9): what the tracing
  // made of the image, display first, and the existing tracing settings. One section open at a
  // time, each with its one view on the result (display only: hand edits are in Retouch).
  // Figures and explanations are in Technical details.
  import StepSection from '$lib/components/StepSection.svelte';
  import TechDetails from '$lib/components/TechDetails.svelte';
  import ViewControls from '$lib/components/ViewControls.svelte';
  import AutoReset from '$lib/components/AutoReset.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import { Separator } from '$lib/components/ui/separator';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import {
    DEFAULT_OPTIONS,
    driven,
    resolved,
    type CornerMode,
    type Guide,
    type GuideKind,
    type LayerResult,
    type Options,
    type Palette,
    type ReportResult,
    type Stats,
  } from '$lib/engine';
  import type { VectorTab } from '$lib/filters';
  import { GEOMETRY_KINDS, REGULARITY_KINDS, REPAIR_KINDS, VECTOR_SECTIONS, type VectorSection } from '$lib/vector';
  import { decimal, percent, t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

  let {
    tab,
    options = $bindable(),
    stats = null,
    palette = null,
    report = null,
    guides = [],
    open = $bindable(null),
    layerResult = null,
    opacity = $bindable(1),
    dim = $bindable(false),
    loading = false,
    error = null,
  }: {
    tab: VectorTab;
    options: Options;
    stats?: Stats | null;
    palette?: Palette | null;
    /** The analysis report (main colors, soft boundaries, junctions). */
    report?: ReportResult | null;
    guides?: Guide[];
    /** The section open (`null`: none, the result alone). */
    open?: VectorSection | null;
    /** The map shown (the boundary status), for its legend. */
    layerResult?: Omit<LayerResult, 'data'> | null;
    opacity?: number;
    dim?: boolean;
    /** The map or the report is being computed (shown after a short delay by the caller). */
    loading?: boolean;
    error?: string | null;
  } = $props();

  const r = $derived(report?.report ?? null);
  const pixel = $derived(stats?.pixelArt ?? false);
  const auto = $derived(driven(options.detail));
  const v = $derived(resolved(options));
  const D = DEFAULT_OPTIONS;
  const int = (x: number) => new Intl.NumberFormat().format(Math.round(x));
  const sections = $derived(VECTOR_SECTIONS[tab]);
  const info = $derived(layerResult && layerResult.info.kind === 'status' ? layerResult.info : null);

  /** Guides of the tracing of some kinds: followed (or forced), off, candidates. */
  function count(kinds: readonly GuideKind[], kind?: GuideKind) {
    const of = guides.filter((g) => (kind ? g.kind === kind : kinds.includes(g.kind)));
    return {
      followed: of.filter((g) => g.status === 'followed' || g.status === 'forced').length,
      off: of.filter((g) => g.status === 'off').length,
      candidates: of.filter((g) => g.status === 'candidate').length,
    };
  }
  const junctions = $derived(r?.shapes.find((c) => c.kind === 'junction') ?? null);
  const totalPixels = $derived(palette?.groups.reduce((n, g) => n + g.pixels, 0) || 1);

  const manual: Record<VectorSection, () => boolean> = {
    palette: () => options.paletteEdit !== null || options.denoise !== null,
    boundaries: () => false,
    geometry: () => options.geometry !== null || options.smoothness !== null,
    smallest: () => options.minAreaPx !== null,
    repair: () => false,
    small: () => options.scale !== null,
    seams: () => options.stacking !== D.stacking || options.fillGaps !== D.fillGaps,
    corners: () =>
      options.corners.mode !== D.corners.mode ||
      options.corners.sharpCount !== null ||
      options.corners.radius !== D.corners.radius,
    regularity: () => false,
  };

  function status(s: VectorSection): string {
    switch (s) {
      case 'palette':
        return palette ? t('retouch.colors.status', { count: palette.groups.length }) : '';
      case 'boundaries':
        return r ? t('vector.boundaries.status', { share: percent(1 - r.features.soft) }) : '';
      case 'geometry':
        return t('refine.geometry.status', { count: count(GEOMETRY_KINDS).followed });
      case 'smallest':
        return t('vector.smallest.status', { area: decimal(v.minAreaPx, 1) });
      case 'small':
        return t('vector.small.status', { value: percent(v.scale) });
      case 'repair': {
        return t('vector.repair.status', {
          strokes: count(REPAIR_KINDS, 'stroke').followed,
          spots: count(REPAIR_KINDS, 'blob').followed,
        });
      }
      case 'seams':
        return [
          t(options.stacking === 'cutout' ? 'refine.shapes.cutout' : 'refine.shapes.stacked'),
          options.fillGaps ? t('refine.shapes.seamsFilled') : null,
        ]
          .filter((x) => x !== null)
          .join(' · ');
      case 'corners':
        return stats ? t('corners.sharpOfTotal', { count: stats.sharpCorners, total: stats.corners }) : '';
      case 'regularity':
        return t('vector.regularity.status', {
          symmetries: count(REGULARITY_KINDS, 'symmetry').followed,
          repeats: count(REGULARITY_KINDS, 'repeat').followed,
        });
    }
  }

  function resetSection(s: VectorSection) {
    switch (s) {
      case 'palette':
        options.paletteEdit = null;
        options.denoise = null;
        break;
      case 'geometry':
        options.geometry = null;
        options.smoothness = null;
        break;
      case 'small':
        options.scale = null;
        break;
      case 'smallest':
        options.minAreaPx = null;
        break;
      case 'seams':
        options.stacking = D.stacking;
        options.fillGaps = D.fillGaps;
        break;
      case 'corners':
        options.corners = { ...options.corners, mode: D.corners.mode, sharpCount: null, radius: D.corners.radius };
        break;
    }
  }
</script>

{#snippet row(label: string, value: string)}
  <dt>{label}</dt>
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

{#snippet ends(labels: string[])}
  <div class="flex justify-between text-xs text-muted-foreground">
    {#each labels as l (l)}<span>{l}</span>{/each}
  </div>
{/snippet}

{#snippet slider(
  id: string,
  label: string,
  value: number,
  autoValue: number,
  isManual: boolean,
  set: (v: number | null) => void,
  range: [number, number, number],
  show: (v: number) => string,
)}
  <div class="flex flex-col gap-2">
    {@render setting(id, label, show(value), { manual: isManual, value: show(autoValue), reset: () => set(null) })}
    <Slider
      {id}
      {label}
      type="single"
      min={range[0]}
      max={range[1]}
      step={range[2]}
      {value}
      onValueChange={(x) => {
        if (x !== value) set(x);
      }}
    />
  </div>
{/snippet}

{#snippet followedFacts(kinds: readonly GuideKind[])}
  {#each kinds as k (k)}
    {@const c = count(kinds, k)}
    {#if c.followed + c.off + c.candidates > 0}
      {@render row(t(`guides.kind.${k}`), `${int(c.followed)} · ${int(c.off)} · ${int(c.candidates)}`)}
    {/if}
  {/each}
{/snippet}

<div class="flex flex-col gap-4 p-4" aria-busy={loading} data-tab={tab}>
  <p class="text-xs text-muted-foreground">{t(`expert.intro.${tab}`)}</p>
  {#if pixel}
    <p class="rounded-md border p-2 text-xs" data-pixel-note>{t('refine.pixelArt')}</p>
  {/if}
  <section aria-label={t(`expert.tab.${tab}`)}>
    <Accordion.Root
      type="single"
      value={open ?? ''}
      onValueChange={(x) => (open = sections.find((s) => s === x) ?? null)}
      class="gap-2"
    >
      {#each sections as s (s)}
        <StepSection
          id={s}
          name={t(`vector.${s}.name`)}
          open={open === s}
          status={status(s)}
          manual={manual[s]()}
          dimmed={pixel && s !== 'palette'}
        >
          <p class="text-xs text-muted-foreground">{t(`vector.${s}.help`)}</p>

          {#if s === 'palette' && palette}
            <ul class="flex flex-col gap-1 text-xs" data-swatches>
              {#each palette.groups as g, i (i)}
                <li class="flex items-center gap-2">
                  <span class="size-4 shrink-0 rounded-sm border" style:background={g.color} aria-hidden="true"></span>
                  <span class="flex-1 font-mono">{g.color}</span>
                  <span class="text-muted-foreground tabular-nums">{percent(g.pixels / totalPixels)}</span>
                </li>
              {/each}
            </ul>
          {/if}
          {#if s === 'palette'}
            <!-- The palette's own smoothing of the prepared image (research 14 §3.7). -->
            {@render slider(
              'denoise',
              t('vector.palette.smoothing'),
              v.denoise,
              auto.denoise,
              options.denoise !== null,
              (x) => (options.denoise = x),
              [0, 1, 0.05],
              percent,
            )}
          {:else if s === 'boundaries'}
            <ViewControls view="status" {info} {error} bind:opacity bind:dim />
          {:else if s === 'geometry'}
            {@render slider(
              'geometry',
              t('geometry.label'),
              v.geometry,
              auto.geometry,
              options.geometry !== null,
              (x) => (options.geometry = x),
              [0, 1, 0.05],
              percent,
            )}
            {@render ends([t('geometry.off'), t('geometry.strong')])}
            {@render slider(
              'smoothness',
              t('advanced.smoothness'),
              v.smoothness,
              auto.smoothness,
              options.smoothness !== null,
              (x) => (options.smoothness = x),
              [0, 1, 0.05],
              percent,
            )}
          {:else if s === 'smallest'}
            {@render slider(
              'minarea',
              t('advanced.minArea'),
              v.minAreaPx,
              auto.minAreaPx,
              options.minAreaPx !== null,
              (x) => (options.minAreaPx = x),
              [0, 64, 0.5],
              (x) => decimal(x, 1),
            )}
          {:else if s === 'small'}
            {@render slider(
              'scale',
              t('geometry.scale'),
              v.scale,
              auto.scale,
              options.scale !== null,
              (x) => (options.scale = x),
              [0, 1, 0.05],
              percent,
            )}
          {:else if s === 'seams'}
            <div class="flex items-center justify-between gap-3">
              <Label for="cutout">{t('advanced.cutout')}</Label>
              <Switch
                id="cutout"
                checked={options.stacking === 'cutout'}
                onCheckedChange={(c) => (options.stacking = c ? 'cutout' : 'stacked')}
              />
            </div>
            <div class="flex items-center justify-between gap-3">
              <Label for="fill-gaps">{t('advanced.fillGaps')}</Label>
              <Switch id="fill-gaps" bind:checked={options.fillGaps} />
            </div>
          {:else if s === 'corners'}
            <ToggleGroup.Root
              type="single"
              variant="outline"
              size="sm"
              class="w-full"
              aria-label={t('corners.label')}
              value={options.corners.sharpCount === null ? options.corners.mode : ''}
              onValueChange={(x) => {
                if (x) options.corners = { ...options.corners, mode: x as CornerMode, sharpCount: null };
              }}
            >
              <ToggleGroup.Item value="automatic" class="flex-1">{t('corners.auto')}</ToggleGroup.Item>
              <ToggleGroup.Item value="sharp" class="flex-1">{t('corners.allSharp')}</ToggleGroup.Item>
              <ToggleGroup.Item value="round" class="flex-1">{t('corners.allRounded')}</ToggleGroup.Item>
            </ToggleGroup.Root>
            <div class="flex flex-col gap-2">
              <Label for="radius">{t('corners.radius')}</Label>
              <Slider
                id="radius"
                label={t('corners.radius')}
                type="single"
                min={-1}
                max={1}
                step={0.05}
                value={options.corners.radius}
                onValueChange={(x) => (options.corners = { ...options.corners, radius: x })}
              />
              {@render ends([t('corners.sharper'), t('corners.bestFit'), t('corners.rounder')])}
            </div>
          {/if}

          {#if manual[s]()}
            <Button variant="ghost" size="sm" class="self-start" onclick={() => resetSection(s)}>
              {t('pre.reset')}
            </Button>
          {/if}

          <TechDetails>
            {#if s === 'palette'}
              {@render facts([
                [t('vector.palette.colors'), int(palette?.groups.length ?? 0)],
                [t('vector.palette.sources'), int(palette?.sources.length ?? 0)],
                ...(r ? [[t('pre.features.colors'), int(r.features.colors)] as [string, string]] : []),
              ])}
              <p>{t('vector.palette.mainHint')}</p>
              <p>{t('vector.palette.smoothingHint')}</p>
            {:else if s === 'boundaries'}
              {#if r}{@render facts([[t('pre.features.soft'), percent(r.features.soft)]])}{/if}
              <p>{t('pre.views.status.hint')}</p>
              {#if info}
                {@render facts([
                  [t('pre.class.status.0'), int(info.counts[0] ?? 0)],
                  [t('pre.class.status.1'), int(info.counts[1] ?? 0)],
                  ...(info.counts.length > 2
                    ? ([
                        [t('pre.class.status.2'), int(info.counts[2] ?? 0)],
                        [t('pre.class.status.3'), int(info.counts[3] ?? 0)],
                      ] as [string, string][])
                    : []),
                ])}
              {/if}
            {:else if s === 'geometry'}
              <p>{t('geometry.hint')}</p>
              <p>{t('advanced.smoothnessHint')}</p>
              <p>{t('vector.geometry.scaleNote')}</p>
              <p>{t('vector.followedLegend')}</p>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">{@render followedFacts(GEOMETRY_KINDS)}</dl>
              {#if junctions}
                {@render facts([[t('vector.geometry.junctions'), int(junctions.kept)]])}
              {/if}
            {:else if s === 'smallest'}
              <p>{t('refine.shapes.minAreaHint')}</p>
            {:else if s === 'small'}
              <p>{t('geometry.scaleHint')}</p>
            {:else if s === 'repair'}
              <p>{t('vector.followedLegend')}</p>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">{@render followedFacts(REPAIR_KINDS)}</dl>
            {:else if s === 'seams'}
              <p>{t('advanced.cutoutHint')}</p>
              <p>{t('advanced.fillGapsHint')}</p>
            {:else if s === 'corners'}
              {#if stats && stats.corners > 0}
                <div class="flex flex-col gap-2 text-foreground">
                  <div class="flex items-center justify-between gap-2">
                    <Label for="sharp-count">{t('corners.sharpCount')}</Label>
                    <span class="text-xs text-muted-foreground tabular-nums">
                      {options.corners.sharpCount ?? stats.sharpCorners} / {stats.corners}
                    </span>
                  </div>
                  <Slider
                    id="sharp-count"
                    label={t('corners.sharpCount')}
                    type="single"
                    min={0}
                    max={stats.corners}
                    step={1}
                    value={options.corners.sharpCount ?? stats.sharpCorners}
                    onValueChange={(x) => (options.corners = { ...options.corners, sharpCount: x })}
                  />
                  {@render ends([t('corners.fewer'), t('corners.more')])}
                </div>
              {/if}
              <p>{t('corners.showHint')}</p>
              <p class="tabular-nums">
                {t('refine.cornerRadiusValue', { value: Math.round(options.corners.radius * 100) })}
              </p>
            {:else if s === 'regularity'}
              <p>{t('vector.followedLegend')}</p>
              <dl class="grid grid-cols-[auto_1fr] gap-x-3 gap-y-0.5">{@render followedFacts(REGULARITY_KINDS)}</dl>
            {/if}
          </TechDetails>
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
