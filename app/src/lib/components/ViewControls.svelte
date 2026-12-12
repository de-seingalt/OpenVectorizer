<script lang="ts">
  // The view switch of a step section (docs/UI.md §8): at most three plain choices, the others
  // and the display settings (opacity, dimming) under "Display"; the legend of a map reads
  // "Less … More" (its numbers with the technical details).
  import { ChevronRight } from '@lucide/svelte';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { CLASS_COLORS, HEAT_GRADIENT, heatValue } from '$lib/analysis';
  import type { LayerInfo } from '$lib/engine';
  import type { View } from '$lib/filters';
  import { decimal, percent, t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

  let {
    views,
    more = [],
    view = $bindable(),
    info = null,
    error = null,
    opacity = $bindable(1),
    dim = $bindable(false),
  }: {
    /** The main views (at most three). */
    views: readonly View[];
    /** Other views, under "Display". */
    more?: readonly View[];
    view: View;
    /** The map shown, for its legend. */
    info?: LayerInfo | null;
    error?: string | null;
    opacity?: number;
    dim?: boolean;
  } = $props();

  const num = (v: number) => decimal(v, Math.abs(v) >= 100 ? 0 : Math.abs(v) >= 10 ? 1 : 2);
  const int = (v: number) => new Intl.NumberFormat().format(Math.round(v));
  /** The view shown is one of the "more" views: open "Display" on it. */
  let displayOpen = $derived(more.includes(view));
</script>

{#snippet switcher(list: readonly View[], label: string)}
  <ToggleGroup.Root
    type="single"
    size="sm"
    variant="outline"
    class="w-full"
    aria-label={label}
    value={list.includes(view) ? view : ''}
    onValueChange={(v) => {
      if (v) view = v as View;
    }}
  >
    {#each list as v (v)}
      <ToggleGroup.Item value={v} class="flex-1 text-xs">{t(`pre.views.${v}.label`)}</ToggleGroup.Item>
    {/each}
  </ToggleGroup.Root>
{/snippet}

<div class="flex flex-col gap-2" id="layer-legend" aria-live="polite">
  {#if views.length > 1}{@render switcher(views, t('pre.view'))}{/if}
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
            <span>
              {info.kind === 'noise' || info.kind === 'edges' || info.kind === 'blur' ? '≥ ' : ''}{num(
                heatValue(info, 255),
              )}
            </span>
          {:else}
            <span>{t('pre.legend.less')}</span>
            <span>{t('pre.legend.more')}</span>
          {/if}
        </div>
      </div>
    {/if}
  {:else if info && info.encoding === 'classes'}
    <ul class="flex flex-col gap-1 text-xs" data-legend="classes">
      {#each CLASS_COLORS[info.kind] ?? [] as color, i (color)}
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
  {/if}
  {#if error}
    <p class="text-xs text-destructive" role="alert">{error}</p>
  {/if}
  {#if view !== 'original' || more.length > 0}
    <Collapsible.Root open={displayOpen} onOpenChange={(v) => (displayOpen = v)}>
      <Collapsible.Trigger
        class="group flex items-center gap-1 rounded-sm text-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none"
        data-display
      >
        <ChevronRight class="size-3.5 transition-transform group-data-[state=open]:rotate-90" aria-hidden="true" />
        {t('pre.display')}
      </Collapsible.Trigger>
      <Collapsible.Content class="mt-2 flex flex-col gap-2">
        {#if more.length > 0}{@render switcher(more, t('pre.moreViews'))}{/if}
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
      </Collapsible.Content>
    </Collapsible.Root>
  {/if}
</div>
