<script lang="ts">
  // The Retouch mode (docs/UI.md §9): the hand edits that exist today, gathered in one place.
  // Only here is the preview interactive: the palette bubbles, a corner picked on the result, and
  // the guides of the tracing turned off or on. One section open at a time; its edits show on
  // the result.
  import { RotateCcw } from '@lucide/svelte';
  import CornerEditor from '$lib/components/CornerEditor.svelte';
  import PaletteEditor from '$lib/components/PaletteEditor.svelte';
  import StepSection from '$lib/components/StepSection.svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Button } from '$lib/components/ui/button';
  import type { CornerInfo, Guide, Options, Palette, Stats } from '$lib/engine';
  import { t } from '$lib/i18n';

  export type RetouchSection = 'colors' | 'corners' | 'guides';

  let {
    options = $bindable(),
    palette = null,
    stats = null,
    corners = [],
    selectedCorner = $bindable(null),
    cornerGroup = $bindable(true),
    guides = [],
    open = $bindable(''),
  }: {
    options: Options;
    palette?: Palette | null;
    stats?: Stats | null;
    corners?: CornerInfo[];
    selectedCorner?: CornerInfo | null;
    cornerGroup?: boolean;
    guides?: Guide[];
    /** The section open, whose edits the preview offers. */
    open?: RetouchSection | '';
  } = $props();

  const pixel = $derived(stats?.pixelArt ?? false);
  const followed = $derived(guides.filter((g) => g.status === 'followed' || g.status === 'forced').length);
  const guideChoices = $derived(options.disabledGuides.length + options.forcedGuides.length);
  const cornerEdits = $derived(options.corners.edits.length);

  // A corner picked on the image opens its section.
  $effect(() => {
    if (selectedCorner) open = 'corners';
  });
</script>

<div class="flex flex-col gap-4 p-4" data-retouch>
  <p class="text-xs text-muted-foreground">{t('retouch.intro')}</p>
  <Accordion.Root
    type="single"
    value={open}
    onValueChange={(v) => {
      open = v === 'colors' || v === 'corners' || v === 'guides' ? v : '';
      if (open !== 'corners') selectedCorner = null;
    }}
    class="gap-2"
  >
    <StepSection
      id="colors"
      name={t('colors.label')}
      open={open === 'colors'}
      status={palette ? t('retouch.colors.status', { count: palette.groups.length }) : ''}
      manual={options.paletteEdit !== null}
    >
      <p class="text-xs text-muted-foreground">{t('retouch.colors.help')}</p>
      {#if palette && palette.groups.length > 0}
        <PaletteEditor bind:options {palette} />
      {/if}
      {#if options.paletteEdit}
        <Button variant="outline" size="sm" onclick={() => (options.paletteEdit = null)}>
          <RotateCcw />
          {t('colors.reset')}
        </Button>
      {/if}
    </StepSection>

    <StepSection
      id="corners"
      name={t('corners.label')}
      open={open === 'corners'}
      dimmed={pixel}
      status={pixel
        ? t('pre.notUsedInPixelArt')
        : cornerEdits > 0
          ? t('retouch.corners.edited', { count: cornerEdits })
          : stats
            ? t('corners.sharpOfTotal', { count: stats.sharpCorners, total: stats.corners })
            : ''}
      manual={cornerEdits > 0}
    >
      <p class="text-xs text-muted-foreground">{t('retouch.corners.help')}</p>
      {#if selectedCorner}
        <CornerEditor
          bind:options
          {corners}
          corner={selectedCorner}
          bind:cornerGroup
          onClose={() => (selectedCorner = null)}
        />
      {/if}
      {#if cornerEdits > 0}
        <Button variant="outline" size="sm" onclick={() => (options.corners = { ...options.corners, edits: [] })}>
          <RotateCcw />
          {t('corners.reset', { count: cornerEdits })}
        </Button>
      {/if}
    </StepSection>

    <StepSection
      id="guides"
      name={t('retouch.guides.name')}
      open={open === 'guides'}
      dimmed={pixel}
      status={pixel ? t('pre.notUsedInPixelArt') : t('guides.followed', { count: followed })}
      manual={guideChoices > 0}
    >
      <p class="text-xs text-muted-foreground">{t('retouch.guides.help')}</p>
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
    </StepSection>
  </Accordion.Root>
  <p class="text-xs text-muted-foreground" data-more-tools>{t('retouch.more')}</p>
</div>
