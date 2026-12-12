<script lang="ts">
  // The Simple tab (docs/UI.md §2): Detail, Colors, HQ and Pixel art. The settings that Detail
  // drives live in the step tabs; set by hand there, they are kept as the slider moves.
  import { RotateCcw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { Checkbox } from '$lib/components/ui/checkbox';
  import { Label } from '$lib/components/ui/label';
  import { Slider } from '$lib/components/ui/slider';
  import { Switch } from '$lib/components/ui/switch';
  import { DEFAULT_OPTIONS, type Options, type Palette, type Stats } from '$lib/engine';
  import { overrides, resetOverrides } from '$lib/overrides';
  import AutoReset from './AutoReset.svelte';
  import PaletteEditor from './PaletteEditor.svelte';
  import { percent, t } from '$lib/i18n';

  let {
    options = $bindable(),
    palette = null,
    stats = null,
  }: {
    options: Options;
    palette?: Palette | null;
    stats?: Stats | null;
  } = $props();

  const D = DEFAULT_OPTIONS;
  /** Pixel art is traced on its grid: the slider drives only its color merging and Rounding (§4.1). */
  const pixel = $derived(stats?.pixelArt ?? false);
  const mode = $derived(options.preprocessing.pixelArt);
  const pixelChecked = $derived(mode === 'on' || (mode === 'auto' && pixel));
  function setPixelArt(on: boolean) {
    // Checking forces pixel art, unchecking forces it off: a choice kept until "Reset all".
    options.preprocessing.pixelArt = on ? 'on' : 'off';
  }
  const kept = $derived(overrides(options).length);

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
</script>

<div class="flex flex-col gap-6 p-4" data-simple>
  {#if kept > 0}
    <div class="flex flex-col gap-2 rounded-md border border-primary/40 bg-primary/5 p-3" role="status" data-overrides>
      <p class="text-xs">{t('overrides.kept', { count: kept })}</p>
      <Button variant="outline" size="sm" onclick={() => resetOverrides(options)}>
        <RotateCcw />
        {t('overrides.reset')}
      </Button>
    </div>
  {/if}

  <section class="flex flex-col gap-3">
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
    <div class="flex justify-between text-xs text-muted-foreground">
      <span>{t('detail.lighter')}</span><span>{t('detail.closer')}</span>
    </div>
    <p class="text-xs text-muted-foreground">{t(pixel ? 'detail.pixelHint' : 'detail.hint')}</p>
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

  <section class="flex items-start gap-3" class:opacity-50={pixel} data-hq>
    <Checkbox id="hq" checked={options.hq} disabled={pixel} onCheckedChange={(c) => (options.hq = c === true)} />
    <div class="flex flex-col gap-1">
      <Label for="hq">{t('hq.label')}</Label>
      <p class="text-xs text-muted-foreground">{t(pixel ? 'hq.pixelHint' : 'hq.hint')}</p>
    </div>
  </section>

  <section class="flex items-start gap-3" data-pixel-art={mode}>
    <Checkbox id="pixel-art" checked={pixelChecked} onCheckedChange={(c) => setPixelArt(c === true)} />
    <div class="flex flex-col gap-1">
      <Label for="pixel-art">{t('pixelArt.label')}</Label>
      <p class="text-xs text-muted-foreground" data-pixel-state>
        {#if mode === 'auto'}
          {t(pixel ? 'pixelArt.detected' : 'pixelArt.notDetected')}
        {:else}
          {t(mode === 'on' ? 'pixelArt.forcedOn' : 'pixelArt.forcedOff')}
        {/if}
      </p>
    </div>
  </section>
</div>
