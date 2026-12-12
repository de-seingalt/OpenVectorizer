<script lang="ts">
  // The Refinement tab (docs/UI.md §3.4): corners, and until the Tracing tab exists, the tracing
  // settings. Those that Detail drives show its value while automatic; set by hand, they are kept
  // as the slider moves (the Simple tab counts them).
  import { RotateCcw, X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { editCorners, targets } from '$lib/corners';
  import {
    DEFAULT_OPTIONS,
    driven,
    resolved,
    type CornerInfo,
    type CornerMode,
    type Guide,
    type Options,
    type Stats,
  } from '$lib/engine';
  import AutoReset from './AutoReset.svelte';
  import { decimal, percent, t } from '$lib/i18n';

  let {
    options = $bindable(),
    stats = null,
    corners = [],
    showCorners = $bindable(false),
    selectedCorner = $bindable(null),
    cornerGroup = $bindable(true),
    guides = [],
    showGuides = $bindable(false),
  }: {
    options: Options;
    stats?: Stats | null;
    corners?: CornerInfo[];
    showCorners?: boolean;
    selectedCorner?: CornerInfo | null;
    cornerGroup?: boolean;
    guides?: Guide[];
    showGuides?: boolean;
  } = $props();
  const guidesFollowed = $derived(guides.filter((g) => g.status === 'followed' || g.status === 'forced').length);
  const guidesCandidates = $derived(guides.filter((g) => g.status === 'candidate').length);
  const guideChoices = $derived(options.disabledGuides.length + options.forcedGuides.length);

  // --- selected corner ------------------------------------------------------------------
  const groupSize = $derived(
    selectedCorner?.group != null ? corners.filter((k) => k.group === selectedCorner!.group).length : 1,
  );
  const selection = $derived(selectedCorner ? targets(corners, selectedCorner, cornerGroup) : []);
  const anyEdited = $derived(selection.some((k) => k.edited));
  function setSharp(sharp: boolean) {
    editCorners(options, selection, { sharp, radius: null });
  }
  function setRadius(radius: number) {
    // The slider also reports its own value when it appears or redraws: ignore that echo,
    // or merely selecting a corner would freeze its radius (and undo a drag in progress).
    const k = selectedCorner;
    if (!k || Math.abs(radius - Math.min(k.radius, k.maxRadius)) < 0.05) return;
    editCorners(options, selection, { sharp: false, radius });
  }

  /** Pixel art is traced on its grid: corners and the tracing settings do not apply (§4.1). */
  const pixel = $derived(stats?.pixelArt ?? false);
  /** The automatic values (from Detail) and the values in force. */
  const auto = $derived(driven(options.detail));
  const r = $derived(resolved(options));
  const D = DEFAULT_OPTIONS;
  const cornersManual = $derived(
    options.corners.mode !== D.corners.mode ||
      options.corners.sharpCount !== null ||
      options.corners.radius !== D.corners.radius,
  );
</script>

<div class="flex flex-col gap-6 p-4" data-refinement>
  {#if pixel}
    <p class="rounded-md border p-2 text-xs" data-pixel-note>{t('refine.pixelArt')}</p>
  {/if}
  <div class="flex flex-col gap-6" class:opacity-50={pixel} inert={pixel}>
    <section class="flex flex-col gap-3" aria-labelledby="corners-label">
      <div class="flex items-center justify-between">
        <span id="corners-label" class="text-sm leading-none font-medium">
          {t('corners.label')}
          {#if stats}
            <span class="ml-1 text-xs font-normal text-muted-foreground tabular-nums">
              {t('corners.sharpOfTotal', { count: stats.sharpCorners, total: stats.corners })}
            </span>
          {/if}
        </span>
        <AutoReset
          manual={cornersManual}
          value={t('corners.auto')}
          setting={t('corners.label')}
          onReset={() => (options.corners = { ...options.corners, mode: D.corners.mode, sharpCount: null, radius: 0 })}
        />
      </div>
      <ToggleGroup.Root
        type="single"
        variant="outline"
        size="sm"
        class="w-full"
        aria-label={t('corners.label')}
        value={options.corners.sharpCount === null ? options.corners.mode : ''}
        onValueChange={(v) => {
          if (v) options.corners = { ...options.corners, mode: v as CornerMode, sharpCount: null };
        }}
      >
        <ToggleGroup.Item value="automatic" class="flex-1">{t('corners.auto')}</ToggleGroup.Item>
        <ToggleGroup.Item value="sharp" class="flex-1">{t('corners.allSharp')}</ToggleGroup.Item>
        <ToggleGroup.Item value="round" class="flex-1">{t('corners.allRounded')}</ToggleGroup.Item>
      </ToggleGroup.Root>

      {#if stats && stats.corners > 0}
        <div class="flex flex-col gap-2">
          <div class="flex items-baseline justify-between">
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
            onValueChange={(v) => (options.corners = { ...options.corners, sharpCount: v })}
          />
          <div class="flex justify-between text-xs text-muted-foreground">
            <span>{t('corners.fewer')}</span><span>{t('corners.more')}</span>
          </div>
        </div>
      {/if}

      <div class="flex flex-col gap-2">
        <div class="flex items-baseline justify-between">
          <Label for="radius">{t('corners.radius')}</Label>
          <span class="text-xs text-muted-foreground tabular-nums">{Math.round(options.corners.radius * 100)}</span>
        </div>
        <Slider
          id="radius"
          label={t('corners.radius')}
          type="single"
          min={-1}
          max={1}
          step={0.05}
          value={options.corners.radius}
          onValueChange={(v) => (options.corners = { ...options.corners, radius: v })}
        />
        <div class="flex justify-between text-xs text-muted-foreground">
          <span>{t('corners.sharper')}</span><span>{t('corners.bestFit')}</span><span>{t('corners.rounder')}</span>
        </div>
      </div>

      {#if stats && stats.corners > 0}
        <div class="flex items-start justify-between gap-3">
          <div class="flex flex-col gap-1">
            <Label for="show-corners">{t('corners.show')}</Label>
            <p class="text-xs text-muted-foreground">{t('corners.showHint')}</p>
          </div>
          <Switch
            id="show-corners"
            checked={showCorners}
            onCheckedChange={(c) => {
              showCorners = c;
              if (!c) selectedCorner = null;
            }}
          />
        </div>
      {/if}

      {#if selectedCorner}
        {@const k = selectedCorner}
        <div class="flex flex-col gap-3 rounded-lg border p-3" role="group" aria-labelledby="corner-title">
          <div class="flex items-center justify-between">
            <span id="corner-title" class="text-sm font-medium">{t('corners.selected')}</span>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={t('common.close')}
              onclick={() => (selectedCorner = null)}
            >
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
            value={k.sharp ? 'sharp' : 'round'}
            onValueChange={(v) => {
              if (v) setSharp(v === 'sharp');
            }}
          >
            <ToggleGroup.Item value="sharp" class="flex-1">{t('corners.sharp')}</ToggleGroup.Item>
            <ToggleGroup.Item value="round" class="flex-1">{t('corners.rounded')}</ToggleGroup.Item>
          </ToggleGroup.Root>
          {#if !k.sharp && k.maxRadius > 0.05}
            <div class="flex flex-col gap-2">
              <div class="flex items-baseline justify-between">
                <Label for="corner-radius">{t('corners.cornerRadius')}</Label>
                <span class="text-xs text-muted-foreground tabular-nums">{decimal(k.radius)} px</span>
              </div>
              <Slider
                id="corner-radius"
                label={t('corners.cornerRadius')}
                type="single"
                min={0}
                max={Math.round(k.maxRadius * 10) / 10}
                step={0.1}
                value={Math.min(k.radius, k.maxRadius)}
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
      {/if}

      {#if options.corners.edits.length > 0}
        <Button variant="outline" size="sm" onclick={() => (options.corners = { ...options.corners, edits: [] })}>
          <RotateCcw />
          {t('corners.reset', { count: options.corners.edits.length })}
        </Button>
      {/if}
    </section>

    <section class="flex flex-col gap-5" aria-labelledby="tracing-label">
      <span id="tracing-label" class="text-xs font-semibold tracking-wide text-muted-foreground uppercase">
        {t('refine.tracing')}
      </span>
      <section class="flex flex-col gap-3">
        <div class="flex items-baseline justify-between">
          <Label for="geometry">{t('geometry.label')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(r.geometry)}</span>
            <AutoReset
              manual={options.geometry !== null}
              value={percent(auto.geometry)}
              setting={t('geometry.label')}
              onReset={() => (options.geometry = null)}
            />
          </span>
        </div>
        <Slider
          id="geometry"
          label={t('geometry.label')}
          type="single"
          min={0}
          max={1}
          step={0.05}
          value={r.geometry}
          onValueChange={(v) => {
            if (v !== r.geometry) options.geometry = v;
          }}
        />
        <div class="flex justify-between text-xs text-muted-foreground">
          <span>{t('geometry.off')}</span><span>{t('geometry.strong')}</span>
        </div>
        <p class="text-xs text-muted-foreground">{t('geometry.hint')}</p>
        <div class="flex items-baseline justify-between">
          <Label for="scale">{t('geometry.scale')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(r.scale)}</span>
            <AutoReset
              manual={options.scale !== null}
              value={percent(auto.scale)}
              setting={t('geometry.scale')}
              onReset={() => (options.scale = null)}
            />
          </span>
        </div>
        <Slider
          id="scale"
          label={t('geometry.scale')}
          type="single"
          min={0}
          max={1}
          step={0.05}
          value={r.scale}
          onValueChange={(v) => {
            if (v !== r.scale) options.scale = v;
          }}
        />
        <p class="text-xs text-muted-foreground">{t('geometry.scaleHint')}</p>
        <div class="flex items-start justify-between gap-3">
          <div class="flex flex-col gap-1">
            <Label for="show-guides">
              {t('guides.show')}
              <span id="guides-count" class="ml-1 text-xs font-normal text-muted-foreground tabular-nums">
                {t('guides.followed', { count: guidesFollowed })}{#if guidesCandidates > 0}&nbsp;· {t(
                    'guides.candidates',
                    {
                      count: guidesCandidates,
                    },
                  )}{/if}
              </span>
            </Label>
            <p class="text-xs text-muted-foreground">{t('guides.hint')}</p>
          </div>
          <Switch id="show-guides" bind:checked={showGuides} />
        </div>
        {#if guideChoices > 0}
          <Button
            variant="outline"
            size="sm"
            onclick={() => {
              options.disabledGuides = [];
              options.forcedGuides = [];
            }}
          >
            <RotateCcw />
            {t('guides.reset', { count: guideChoices })}
          </Button>
        {/if}
      </section>
      <section class="flex flex-col gap-3">
        <div class="flex items-baseline justify-between">
          <Label for="smoothness">{t('advanced.smoothness')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(r.smoothness)}</span>
            <AutoReset
              manual={options.smoothness !== null}
              value={percent(auto.smoothness)}
              setting={t('advanced.smoothness')}
              onReset={() => (options.smoothness = null)}
            />
          </span>
        </div>
        <Slider
          id="smoothness"
          label={t('advanced.smoothness')}
          type="single"
          min={0}
          max={1}
          step={0.05}
          value={r.smoothness}
          onValueChange={(v) => {
            if (v !== r.smoothness) options.smoothness = v;
          }}
        />
        <p class="text-xs text-muted-foreground">{t('advanced.smoothnessHint')}</p>
      </section>
      <section class="flex flex-col gap-3">
        <div class="flex items-baseline justify-between">
          <Label for="minarea">{t('advanced.minArea')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{decimal(r.minAreaPx, 1)}</span>
            <AutoReset
              manual={options.minAreaPx !== null}
              value={decimal(auto.minAreaPx, 1)}
              setting={t('advanced.minArea')}
              onReset={() => (options.minAreaPx = null)}
            />
          </span>
        </div>
        <Slider
          id="minarea"
          label={t('advanced.minArea')}
          type="single"
          min={0}
          max={64}
          step={0.5}
          value={r.minAreaPx}
          onValueChange={(v) => {
            if (v !== r.minAreaPx) options.minAreaPx = v;
          }}
        />
      </section>
      <section class="flex items-start justify-between gap-3">
        <div class="flex flex-col gap-1">
          <Label for="cutout">{t('advanced.cutout')}</Label>
          <p class="text-xs text-muted-foreground">{t('advanced.cutoutHint')}</p>
        </div>
        <Switch
          id="cutout"
          checked={options.stacking === 'cutout'}
          onCheckedChange={(c) => (options.stacking = c ? 'cutout' : 'stacked')}
        />
      </section>
      <section class="flex items-start justify-between gap-3">
        <div class="flex flex-col gap-1">
          <Label for="fill-gaps">{t('advanced.fillGaps')}</Label>
          <p class="text-xs text-muted-foreground">{t('advanced.fillGapsHint')}</p>
        </div>
        <Switch id="fill-gaps" bind:checked={options.fillGaps} />
      </section>
    </section>
  </div>
</div>
