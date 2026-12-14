<script lang="ts">
  // The editor of the corner selected on the result (Retouch mode, docs/UI.md §9): sharp or
  // rounded, its radius, back to automatic; with its group of similar corners, or alone.
  import { RotateCcw, X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { editCorners, targets } from '$lib/corners';
  import type { CornerInfo, Options } from '$lib/engine';
  import { decimal, t } from '$lib/i18n';

  let {
    options = $bindable(),
    corners,
    corner,
    cornerGroup = $bindable(true),
    onClose,
  }: {
    options: Options;
    corners: CornerInfo[];
    corner: CornerInfo;
    cornerGroup?: boolean;
    onClose: () => void;
  } = $props();

  const groupSize = $derived(corner.group != null ? corners.filter((k) => k.group === corner.group).length : 1);
  const selection = $derived(targets(corners, corner, cornerGroup));
  const anyEdited = $derived(selection.some((k) => k.edited));
  function setSharp(sharp: boolean) {
    editCorners(options, selection, { sharp, radius: null });
  }
  function setRadius(radius: number) {
    // The slider also reports its own value when it appears or redraws: ignore that echo,
    // or merely selecting a corner would freeze its radius (and undo a drag in progress).
    if (Math.abs(radius - Math.min(corner.radius, corner.maxRadius)) < 0.05) return;
    editCorners(options, selection, { sharp: false, radius });
  }
</script>

<div class="flex flex-col gap-3 rounded-lg border p-3" role="group" aria-labelledby="corner-title" data-corner-editor>
  <div class="flex items-center justify-between">
    <span id="corner-title" class="text-sm font-medium">{t('corners.selected')}</span>
    <Button variant="ghost" size="icon-sm" aria-label={t('common.close')} onclick={onClose}>
      <X />
    </Button>
  </div>
  {#if groupSize > 1}
    <div class="flex items-center justify-between gap-2">
      <Label for="corner-group" class="text-xs font-normal">
        {t('corners.wholeGroup', { count: groupSize })}
      </Label>
      <Switch id="corner-group" bind:checked={cornerGroup} />
    </div>
  {/if}
  <ToggleGroup.Root
    type="single"
    variant="outline"
    size="sm"
    class="w-full"
    aria-label={t('corners.selected')}
    value={corner.sharp ? 'sharp' : 'round'}
    onValueChange={(v) => {
      if (v) setSharp(v === 'sharp');
    }}
  >
    <ToggleGroup.Item value="sharp" class="flex-1">{t('corners.sharp')}</ToggleGroup.Item>
    <ToggleGroup.Item value="round" class="flex-1">{t('corners.rounded')}</ToggleGroup.Item>
  </ToggleGroup.Root>
  {#if !corner.sharp && corner.maxRadius > 0.05}
    <div class="flex flex-col gap-2">
      <div class="flex items-baseline justify-between">
        <Label for="corner-radius">{t('corners.cornerRadius')}</Label>
        <span class="text-xs text-muted-foreground tabular-nums">{decimal(corner.radius)} px</span>
      </div>
      <Slider
        id="corner-radius"
        label={t('corners.cornerRadius')}
        type="single"
        min={0}
        max={Math.round(corner.maxRadius * 10) / 10}
        step={0.1}
        value={Math.min(corner.radius, corner.maxRadius)}
        onValueChange={setRadius}
      />
    </div>
  {/if}
  {#if anyEdited}
    <Button variant="ghost" size="sm" onclick={() => editCorners(options, selection, null)}>
      <RotateCcw />
      {t('corners.revert')}
    </Button>
  {/if}
</div>
