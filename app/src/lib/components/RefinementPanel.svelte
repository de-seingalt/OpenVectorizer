<script lang="ts">
  // The Refinement tab (docs/UI.md §3.4, §8): corners and, until the Tracing tab exists, the
  // tracing settings, in three sections (Corners, Geometry, Shapes). Those that Detail drives show
  // its value while automatic; set by hand, they are kept as the slider moves (the Simple tab
  // counts them). Explanations and rare settings are in each section's Technical details.
  import { RotateCcw, X } from '@lucide/svelte';
  import StepSection from '$lib/components/StepSection.svelte';
  import TechDetails from '$lib/components/TechDetails.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Button } from '$lib/components/ui/button';
  import { Label } from '$lib/components/ui/label';
  import { Separator } from '$lib/components/ui/separator';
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
  import { prefs } from '$lib/prefs.svelte';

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
      options.corners.radius !== D.corners.radius ||
      options.smoothness !== null,
  );
  const geometryManual = $derived(options.geometry !== null || options.scale !== null || guideChoices > 0);
  const shapesManual = $derived(
    options.minAreaPx !== null || options.stacking !== D.stacking || options.fillGaps !== D.fillGaps,
  );

  type SectionId = 'corners' | 'geometry' | 'shapes';
  let open = $state<SectionId | ''>('');
  // A corner selected on the image opens its section.
  $effect(() => {
    if (selectedCorner) open = 'corners';
  });

  const mode = (manual: boolean) => t(manual ? 'refine.manual' : 'refine.auto');
  const cornersStatus = $derived(
    stats ? t('corners.sharpOfTotal', { count: stats.sharpCorners, total: stats.corners }) : '',
  );
  const geometryStatus = $derived(
    `${mode(geometryManual)} · ${t('refine.geometry.status', { count: guidesFollowed })}`,
  );
  const shapesStatus = $derived(
    [
      t(options.stacking === 'cutout' ? 'refine.shapes.cutout' : 'refine.shapes.stacked'),
      options.fillGaps ? t('refine.shapes.seamsFilled') : null,
    ]
      .filter((x) => x !== null)
      .join(' · '),
  );
</script>

{#snippet setting(
  id: string,
  label: string,
  value: string,
  a: { manual: boolean; value: string; reset: () => void } | null,
)}
  <div class="flex items-center justify-between gap-2">
    <Label for={id}>{label}</Label>
    <span class="flex items-center gap-1.5">
      {#if value}<span class="text-xs text-muted-foreground tabular-nums">{value}</span>{/if}
      {#if a}<AutoReset quiet manual={a.manual} value={a.value} setting={label} onReset={a.reset} />{/if}
    </span>
  </div>
{/snippet}

{#snippet ends(labels: string[])}
  <div class="flex justify-between text-xs text-muted-foreground">
    {#each labels as l (l)}<span>{l}</span>{/each}
  </div>
{/snippet}

{#snippet help(text: string)}
  <p class="text-xs text-muted-foreground">{text}</p>
{/snippet}

<div class="flex flex-col gap-4 p-4" data-refinement>
  <p class="text-xs text-muted-foreground">{t('refine.intro')}</p>
  {#if pixel}
    <p class="rounded-md border p-2 text-xs" data-pixel-note>{t('refine.pixelArt')}</p>
  {/if}
  <section aria-label={t('refine.sections')} class:opacity-50={pixel} inert={pixel}>
    <Accordion.Root
      type="single"
      value={open}
      onValueChange={(v) => (open = v === 'corners' || v === 'geometry' || v === 'shapes' ? v : '')}
      class="gap-2"
    >
      <!-- Corners -->
      <StepSection
        id="corners"
        name={t('corners.label')}
        open={open === 'corners'}
        status={cornersStatus}
        manual={cornersManual || options.corners.edits.length > 0}
      >
        {@render help(t('refine.corners.help'))}
        <div class="flex items-center gap-2">
          <ToggleGroup.Root
            type="single"
            variant="outline"
            size="sm"
            class="flex-1"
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
        </div>

        <div class="flex flex-col gap-2">
          {@render setting('radius', t('corners.radius'), '', null)}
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
          {@render ends([t('corners.sharper'), t('corners.bestFit'), t('corners.rounder')])}
        </div>

        {#if stats && stats.corners > 0}
          <div class="flex items-center justify-between gap-3">
            <Label for="show-corners">{t('corners.show')}</Label>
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
        {#if cornersManual}
          <Button
            variant="ghost"
            size="sm"
            class="self-start"
            onclick={() => {
              options.corners = {
                ...options.corners,
                mode: D.corners.mode,
                sharpCount: null,
                radius: D.corners.radius,
              };
              options.smoothness = null;
            }}
          >
            {t('pre.reset')}
          </Button>
        {/if}

        <TechDetails>
          {#if showCorners}<p>{t('corners.showHint')}</p>{/if}
          {#if stats && stats.corners > 0}
            <div class="flex flex-col gap-2 text-foreground">
              {@render setting(
                'sharp-count',
                t('corners.sharpCount'),
                `${options.corners.sharpCount ?? stats.sharpCorners} / ${stats.corners}`,
                null,
              )}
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
              {@render ends([t('corners.fewer'), t('corners.more')])}
            </div>
          {/if}
          <div class="flex flex-col gap-2 text-foreground">
            {@render setting('smoothness', t('advanced.smoothness'), percent(r.smoothness), {
              manual: options.smoothness !== null,
              value: percent(auto.smoothness),
              reset: () => (options.smoothness = null),
            })}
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
          </div>
          <p>{t('advanced.smoothnessHint')}</p>
          {#if prefs.technical}
            <p class="tabular-nums">
              {t('refine.cornerRadiusValue', { value: Math.round(options.corners.radius * 100) })}
            </p>
          {/if}
        </TechDetails>
      </StepSection>

      <!-- Geometry: lines, arcs, circles, symmetries; the guides the tracing follows -->
      <StepSection
        id="geometry"
        name={t('geometry.label')}
        open={open === 'geometry'}
        status={geometryStatus}
        manual={geometryManual}
      >
        {@render help(t('refine.geometry.help'))}
        <div class="flex flex-col gap-2">
          {@render setting('geometry', t('geometry.label'), percent(r.geometry), {
            manual: options.geometry !== null,
            value: percent(auto.geometry),
            reset: () => (options.geometry = null),
          })}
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
          {@render ends([t('geometry.off'), t('geometry.strong')])}
        </div>
        <div class="flex items-center justify-between gap-3">
          <Label for="show-guides">
            {t('guides.show')}
            <span id="guides-count" class="ml-1 text-xs font-normal text-muted-foreground tabular-nums">
              {t('guides.followed', { count: guidesFollowed })}{#if guidesCandidates > 0}&nbsp;· {t(
                  'guides.candidates',
                  { count: guidesCandidates },
                )}{/if}
            </span>
          </Label>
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
        <TechDetails>
          <p>{t('geometry.hint')}</p>
          {#if showGuides}<p>{t('guides.hint')}</p>{/if}
          <div class="flex flex-col gap-2 text-foreground">
            {@render setting('scale', t('geometry.scale'), percent(r.scale), {
              manual: options.scale !== null,
              value: percent(auto.scale),
              reset: () => (options.scale = null),
            })}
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
          </div>
          <p>{t('geometry.scaleHint')}</p>
        </TechDetails>
      </StepSection>

      <!-- Shapes: the smallest shape kept, how shapes fit together -->
      <StepSection
        id="shapes"
        name={t('refine.shapes.name')}
        open={open === 'shapes'}
        status={shapesStatus}
        manual={shapesManual}
      >
        {@render help(t('refine.shapes.help'))}
        <div class="flex flex-col gap-2">
          {@render setting('minarea', t('advanced.minArea'), decimal(r.minAreaPx, 1), {
            manual: options.minAreaPx !== null,
            value: decimal(auto.minAreaPx, 1),
            reset: () => (options.minAreaPx = null),
          })}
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
        </div>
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
        <TechDetails>
          <p>{t('refine.shapes.minAreaHint')}</p>
          <p>{t('advanced.cutoutHint')}</p>
          <p>{t('advanced.fillGapsHint')}</p>
        </TechDetails>
      </StepSection>
    </Accordion.Root>
  </section>
  <Separator />
  <div class="flex items-center justify-between gap-3">
    <Label for="show-technical-refinement" class="text-xs font-normal text-muted-foreground">{t('tech.show')}</Label>
    <Switch id="show-technical-refinement" checked={prefs.technical} onCheckedChange={(on) => (prefs.technical = on)} />
  </div>
</div>
