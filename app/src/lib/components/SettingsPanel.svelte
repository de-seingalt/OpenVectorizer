<script lang="ts">
  import { ChevronRight, Languages, RotateCcw, X } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import * as ToggleGroup from '$lib/components/ui/toggle-group';
  import { editCorners, targets } from '$lib/corners';
  import {
    DEFAULT_OPTIONS,
    type CornerInfo,
    type CornerMode,
    type Guide,
    type Options,
    type Palette,
    type Quality,
    type Stats,
  } from '$lib/engine';
  import AutoReset from './AutoReset.svelte';
  import PaletteEditor from './PaletteEditor.svelte';
  import { decimal, i18n, locales, percent, setLocale, t } from '$lib/i18n';

  let {
    options = $bindable(),
    palette = null,
    stats = null,
    corners = [],
    showCorners = $bindable(false),
    selectedCorner = $bindable(null),
    cornerGroup = $bindable(true),
    guides = [],
    showGuides = $bindable(false),
  }: {
    options: Options;
    palette?: Palette | null;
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

  /** Pixel art is traced on its grid: detail, corners and geometry do not apply (§4.1). */
  const pixel = $derived(stats?.pixelArt ?? false);
  const auto = $derived(options.maxColors === 0);
  const maxSources = $derived(Math.max(2, palette?.sources.length ?? 24));
  function setAuto(on: boolean) {
    // Leaving automatic mode starts from the number of colors currently found.
    options.paletteEdit = null;
    options.maxColors = on ? 0 : Math.min(maxSources, Math.max(2, palette?.groups.length ?? 8));
  }
  function setMaxColors(v: number) {
    // A new color count regroups the tints automatically: manual edits are dropped.
    options.paletteEdit = null;
    options.maxColors = v;
  }

  const qualities: Quality[] = ['fast', 'balanced', 'precise'];
  /** The automatic values (docs/UI.md §2): the engine's defaults. */
  const D = DEFAULT_OPTIONS;
  const cornersManual = $derived(
    options.corners.mode !== D.corners.mode ||
      options.corners.sharpCount !== null ||
      options.corners.radius !== D.corners.radius,
  );
  const localeName = $derived(locales.find((l) => l.code === i18n.locale)?.name ?? i18n.locale);
</script>

<div class="flex flex-col gap-6 p-4">
  <section class="flex flex-col gap-2" aria-labelledby="quality-label">
    <div class="flex items-center justify-between gap-2">
      <span id="quality-label" class="text-sm leading-none font-medium">{t('quality.label')}</span>
      <AutoReset
        manual={options.quality !== D.quality}
        value={t(`quality.${D.quality}`)}
        setting={t('quality.label')}
        onReset={() => (options.quality = D.quality)}
      />
    </div>
    <ToggleGroup.Root
      type="single"
      variant="outline"
      class="w-full"
      aria-labelledby="quality-label"
      value={options.quality}
      onValueChange={(v) => {
        if (v) options.quality = v as Quality;
      }}
    >
      {#each qualities as q (q)}
        <ToggleGroup.Item value={q} class="flex-1">{t(`quality.${q}`)}</ToggleGroup.Item>
      {/each}
    </ToggleGroup.Root>
    <p class="text-xs text-muted-foreground">{t(`quality.${options.quality}Hint`)}</p>
  </section>

  {#if pixel}
    <p class="rounded-md border p-2 text-xs" data-pixel-note>{t('pre.pixelArtSimple')}</p>
  {/if}
  <section class="flex flex-col gap-3" class:opacity-50={pixel} inert={pixel}>
    <div class="flex items-baseline justify-between">
      <Label for="detail">{t('detail.label')}</Label>
      <span class="flex items-center gap-1.5">
        <span class="text-xs text-muted-foreground tabular-nums">{percent(options.detail)}</span>
        <AutoReset
          manual={options.detail !== D.detail}
          value={percent(D.detail)}
          setting={t('detail.label')}
          onReset={() => (options.detail = D.detail)}
        />
      </span>
    </div>
    <Slider
      id="detail"
      label={t('detail.label')}
      type="single"
      min={0}
      max={1}
      step={0.05}
      bind:value={options.detail}
    />
    <p class="text-xs text-muted-foreground">{t('detail.hint')}</p>
  </section>

  <section class="flex flex-col gap-3" aria-labelledby="colors-label">
    <div class="flex items-center justify-between">
      <span id="colors-label" class="text-sm leading-none font-medium">
        {t('colors.label')}
        {#if palette}
          <span class="ml-1 text-xs font-normal text-muted-foreground tabular-nums">{palette.groups.length}</span>
        {/if}
      </span>
      <div class="flex items-center gap-2">
        <Label for="colors-auto" class="text-xs font-normal text-muted-foreground">{t('colors.auto')}</Label>
        <Switch id="colors-auto" checked={auto} onCheckedChange={setAuto} />
      </div>
    </div>
    {#if !auto}
      <div class="flex items-center gap-3">
        <Slider
          id="colors"
          type="single"
          min={2}
          max={maxSources}
          step={1}
          value={options.maxColors}
          onValueChange={setMaxColors}
          label={t('colors.max')}
        />
        <span class="w-6 text-right text-xs text-muted-foreground tabular-nums">{options.maxColors}</span>
      </div>
    {/if}
    {#if palette && palette.groups.length > 0}
      <PaletteEditor bind:options {palette} />
      {#if options.paletteEdit}
        <Button variant="outline" size="sm" onclick={() => (options.paletteEdit = null)}>
          <RotateCcw />
          {t('colors.reset')}
        </Button>
      {/if}
    {/if}
  </section>

  <section class="flex flex-col gap-3" aria-labelledby="corners-label" class:opacity-50={pixel} inert={pixel}>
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
          <Button variant="ghost" size="icon-sm" aria-label={t('common.close')} onclick={() => (selectedCorner = null)}>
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

  <Collapsible.Root>
    <Collapsible.Trigger
      class="group flex w-full items-center gap-1 text-xs font-semibold tracking-wide text-muted-foreground uppercase hover:text-foreground"
    >
      <ChevronRight class="size-4 transition-transform group-data-[state=open]:rotate-90" />
      {t('advanced.label')}
    </Collapsible.Trigger>
    <Collapsible.Content class="flex flex-col gap-5 pt-4">
      <section class="flex flex-col gap-3" class:opacity-50={pixel} inert={pixel}>
        <div class="flex items-baseline justify-between">
          <Label for="geometry">{t('geometry.label')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(options.geometry)}</span>
            <AutoReset
              manual={options.geometry !== D.geometry}
              value={percent(D.geometry)}
              setting={t('geometry.label')}
              onReset={() => (options.geometry = D.geometry)}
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
          bind:value={options.geometry}
        />
        <div class="flex justify-between text-xs text-muted-foreground">
          <span>{t('geometry.off')}</span><span>{t('geometry.strong')}</span>
        </div>
        <p class="text-xs text-muted-foreground">{t('geometry.hint')}</p>
        <div class="flex items-baseline justify-between">
          <Label for="scale">{t('geometry.scale')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(options.scale)}</span>
            <AutoReset
              manual={options.scale !== D.scale}
              value={percent(D.scale)}
              setting={t('geometry.scale')}
              onReset={() => (options.scale = D.scale)}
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
          bind:value={options.scale}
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
      <section class="flex flex-col gap-3" class:opacity-50={pixel} inert={pixel}>
        <div class="flex items-baseline justify-between">
          <Label for="smoothness">{t('advanced.smoothness')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{percent(options.smoothness)}</span>
            <AutoReset
              manual={options.smoothness !== D.smoothness}
              value={percent(D.smoothness)}
              setting={t('advanced.smoothness')}
              onReset={() => (options.smoothness = D.smoothness)}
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
          bind:value={options.smoothness}
        />
        <p class="text-xs text-muted-foreground">{t('advanced.smoothnessHint')}</p>
      </section>
      <section class="flex flex-col gap-3" class:opacity-50={pixel} inert={pixel}>
        <div class="flex items-baseline justify-between">
          <Label for="minarea">{t('advanced.minArea')}</Label>
          <span class="flex items-center gap-1.5">
            <span class="text-xs text-muted-foreground tabular-nums">{options.minAreaPx}</span>
            <AutoReset
              manual={options.minAreaPx !== D.minAreaPx}
              value={String(D.minAreaPx)}
              setting={t('advanced.minArea')}
              onReset={() => (options.minAreaPx = D.minAreaPx)}
            />
          </span>
        </div>
        <Slider
          id="minarea"
          label={t('advanced.minArea')}
          type="single"
          min={0}
          max={64}
          step={1}
          bind:value={options.minAreaPx}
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
      <section class="flex items-start justify-between gap-3" class:opacity-50={pixel} inert={pixel}>
        <div class="flex flex-col gap-1">
          <Label for="fill-gaps">{t('advanced.fillGaps')}</Label>
          <p class="text-xs text-muted-foreground">{t('advanced.fillGapsHint')}</p>
        </div>
        <Switch id="fill-gaps" bind:checked={options.fillGaps} />
      </section>
      <Button variant="outline" size="sm" onclick={() => (options = structuredClone(DEFAULT_OPTIONS))}>
        <RotateCcw />
        {t('advanced.reset')}
      </Button>
    </Collapsible.Content>
  </Collapsible.Root>

  <section class="flex items-center justify-between gap-3">
    <span id="language-label" class="text-sm leading-none font-medium">{t('language.label')}</span>
    <DropdownMenu.Root>
      <DropdownMenu.Trigger>
        {#snippet child({ props })}
          <Button {...props} variant="outline" size="sm" aria-labelledby="language-label language-current">
            <Languages />
            <span id="language-current">{localeName}</span>
          </Button>
        {/snippet}
      </DropdownMenu.Trigger>
      <DropdownMenu.Content align="end">
        <DropdownMenu.RadioGroup value={i18n.locale} onValueChange={setLocale}>
          {#each locales as l (l.code)}
            <DropdownMenu.RadioItem value={l.code} lang={l.code}>{l.name}</DropdownMenu.RadioItem>
          {/each}
        </DropdownMenu.RadioGroup>
      </DropdownMenu.Content>
    </DropdownMenu.Root>
  </section>
</div>
