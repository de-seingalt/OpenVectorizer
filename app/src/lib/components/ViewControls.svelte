<script lang="ts">
  // The view of a section (docs/UI.md §8–§9): one view per section, so no switch; its legend (a
  // map reads "Less … More", its numbers with the technical details) and, under "Display", the
  // opacity of the view and the dimming of the image under it.
  import { ChevronRight } from '@lucide/svelte';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import { CLASS_COLORS, HEAT_GRADIENT, heatValue } from '$lib/analysis';
  import type { LayerInfo } from '$lib/engine';
  import type { View } from '$lib/filters';
  import { decimal, percent, t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

  let {
    view,
    info = null,
    error = null,
    opacity = $bindable(1),
    dim = $bindable(false),
  }: {
    /** The view of the section. */
    view: View;
    /** The map shown, for its legend. */
    info?: LayerInfo | null;
    error?: string | null;
    opacity?: number;
    dim?: boolean;
  } = $props();

  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  let displayOpen = $state(false);
  // The colors the engine paints the perception maps with (crates/core/src/inspect.rs).
  const TEXTURE = 'rgb(232 232 232)';
  const FLAT = 'rgb(200 200 190)';
  const GENTLE = 'rgb(120 220 230)';
  const STEEP = 'rgb(60 40 200)';
  /** The heat maps whose scale has a caption and named ends in the locales. */
  const SCALES = ['noise', 'blocks', 'busy', 'thresholds', 'edges', 'blur'] as const;
  const scaleOf = (k: LayerInfo['kind']) => SCALES.find((x) => x === k) ?? null;
</script>

<div class="flex flex-col gap-2" id="layer-legend" aria-live="polite">
  {#if info && info.encoding === 'heat'}
    {#if info.counts[0] === 0}
      <p class="text-xs">{t('pre.legend.empty')}</p>
    {:else}
      {@const scale = scaleOf(info.kind)}
      <div class="flex flex-col gap-1" data-legend="heat">
        {#if scale}<p class="text-xs font-medium">{t(`pre.legend.scale.${scale}.caption`)}</p>{/if}
        <div class="h-2 rounded-sm" style:background={HEAT_GRADIENT} aria-hidden="true"></div>
        {#if scale}
          <div class="flex justify-between text-xs text-muted-foreground">
            <span>{t(`pre.legend.scale.${scale}.low`)}</span>
            <span>{t(`pre.legend.scale.${scale}.high`)}</span>
          </div>
        {/if}
        {#if prefs.technical}
          <div class="flex justify-between text-xs text-muted-foreground tabular-nums" data-legend-values>
            <span>{num(heatValue(info, 1))}</span>
            {#if info.log}<span>{num(heatValue(info, 128))}</span>{/if}
            <span>
              {info.kind === 'noise' || info.kind === 'edges' || info.kind === 'blur' ? '≥ ' : ''}{num(
                heatValue(info, 255),
              )}
            </span>
          </div>
        {/if}
      </div>
    {/if}
  {:else if info && info.encoding === 'classes'}
    <ul class="flex flex-col gap-1 text-xs" data-legend="classes">
      {#each (CLASS_COLORS[info.kind] ?? []).slice(0, Math.max(info.counts.length, 2)) as color, i (color)}
        <li class="flex items-center gap-2">
          <span class="size-2.5 shrink-0 rounded-full" style:background={color} aria-hidden="true"></span>
          <span class="flex-1">{t(`pre.class.${info.kind}.${i}` as 'pre.class.status.0')}</span>
          {#if prefs.technical}
            <span class="text-muted-foreground tabular-nums">{int(info.counts[i] ?? 0)}</span>
          {/if}
        </li>
      {/each}
    </ul>
  {:else if info && info.kind === 'zones'}
    <p class="text-xs" data-legend="zones">{t('pre.zones.count', { count: info.counts[0] ?? 0 })}</p>
    <ul class="flex flex-col gap-1 text-xs">
      {#each info.legend.slice(0, 8) as entry, i (i)}
        <li class="flex items-center gap-2">
          <span class="size-2.5 shrink-0 rounded-sm" style:background="rgb({entry.color.join(' ')})" aria-hidden="true"
          ></span>
          <span class="flex-1">
            {typeof entry.hue === 'number'
              ? t('pre.zones.hue', { hue: Math.round(entry.hue) })
              : t('pre.zones.neutral')}
          </span>
          <span class="text-muted-foreground tabular-nums">{percent(entry.share)}</span>
        </li>
      {/each}
    </ul>
    {#if info.legend.length > 8}
      <p class="text-xs text-muted-foreground">{t('pre.zones.more', { count: info.legend.length - 8 })}</p>
    {/if}
  {:else if info && info.kind === 'salient' && info.salient}
    {#if info.salient.zones === 0}
      <p class="text-xs" data-legend="salient">{t('pre.salient.none')}</p>
    {:else}
      <ul class="flex flex-col gap-1 text-xs" data-legend="salient">
        {#each info.legend.slice(0, 8) as entry, i (i)}
          <li class="flex items-center gap-2">
            <span
              class="size-2.5 shrink-0 rounded-sm"
              style:background="rgb({entry.color.join(' ')})"
              aria-hidden="true"
            ></span>
            <span class="flex-1">
              {typeof entry.hue === 'number'
                ? t('pre.zones.hue', { hue: Math.round(entry.hue) })
                : t('pre.zones.neutral')}
            </span>
            <span class="text-muted-foreground tabular-nums">{t('pre.zones.count', { count: entry.zones })}</span>
          </li>
        {/each}
        {#if info.salient.textures > 0}
          <li class="flex items-center gap-2">
            <span class="size-2.5 shrink-0 rounded-sm border" style:background={TEXTURE} aria-hidden="true"></span>
            <span class="flex-1">{t('pre.salient.texture')}</span>
            <span class="text-muted-foreground tabular-nums">{int(info.salient.textures)}</span>
          </li>
        {/if}
      </ul>
    {/if}
  {:else if info && info.kind === 'smooth' && info.smooth}
    {#if info.smooth.gradients === 0}
      <p class="text-xs" data-legend="smooth">{t('pre.smooth.none')}</p>
    {:else}
      <div class="flex flex-col gap-1" data-legend="smooth">
        <p class="text-xs font-medium">{t('pre.smooth.caption')}</p>
        <div
          class="h-2 rounded-sm"
          style:background="linear-gradient(to right, {GENTLE}, {STEEP})"
          aria-hidden="true"
        ></div>
        <div class="flex justify-between text-xs text-muted-foreground">
          <span>{t('pre.smooth.gentle')}</span>
          <span>{t('pre.smooth.steep')}</span>
        </div>
        <p class="flex items-center gap-2 text-xs">
          <span class="size-2.5 shrink-0 rounded-sm" style:background={FLAT} aria-hidden="true"></span>
          {t('pre.smooth.flatLegend')}
        </p>
      </div>
    {/if}
  {/if}
  {#if error}
    <p class="text-xs text-destructive" role="alert">{error}</p>
  {/if}
  {#if view !== 'original'}
    <Collapsible.Root open={displayOpen} onOpenChange={(v) => (displayOpen = v)}>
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
