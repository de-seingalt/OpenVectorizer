<script lang="ts">
  import {
    ClipboardPaste,
    Download,
    FolderOpen,
    ImagePlus,
    Loader2,
    Moon,
    Sun,
    Copy,
    ChevronDown,
  } from '@lucide/svelte';
  import { ModeWatcher, toggleMode } from 'mode-watcher';
  import { toast } from 'svelte-sonner';
  import { untrack } from 'svelte';
  import PreprocessingPanel from '$lib/components/PreprocessingPanel.svelte';
  import SettingsPanel from '$lib/components/SettingsPanel.svelte';
  import Viewer from '$lib/components/Viewer.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { Toaster } from '$lib/components/ui/sonner';
  import * as Tabs from '$lib/components/ui/tabs';
  import { coverage, render, type Overlay } from '$lib/analysis';
  import { FILTERS, SHAPE_KINDS, type FilterId, type ShapeKind, type View } from '$lib/filters';
  import { editCorners, findCorner, targets } from '$lib/corners';
  import { toggleGuide } from '$lib/guides';
  import {
    DEFAULT_OPTIONS,
    DEFAULT_ZONE_SETTINGS,
    Engine,
    SupersededError,
    type CornerInfo,
    type Guide,
    type LayerResult,
    type Options,
    type Palette,
    type ReportResult,
    type BaseShape,
    type ShapeList,
    type Stats,
    type ZoneSettings,
  } from '$lib/engine';
  import { Delayed } from '$lib/delayed.svelte';
  import { decimal, t } from '$lib/i18n';
  import { ACCEPTED_TYPES, baseName, loadImage, type LoadedImage } from '$lib/image';
  import { analysisCap, pickImage, saveText } from '$lib/platform';

  const engine = new Engine();

  let image = $state<LoadedImage | null>(null);
  let options = $state<Options>(structuredClone(DEFAULT_OPTIONS));
  let svg = $state<string | null>(null);
  let stats = $state<Stats | null>(null);
  let palette = $state<Palette | null>(null);
  let corners = $state<CornerInfo[]>([]);
  let showCorners = $state(false);
  let selectedCorner = $state<CornerInfo | null>(null);
  let cornerGroup = $state(true); // edits apply to the whole group of the corner
  let guides = $state<Guide[]>([]);
  let showGuides = $state(false);
  let ms = $state(0);
  // Vectorization requests, numbered: busy until the latest one has given a result or failed
  // (a result of an earlier one is shown meanwhile, still as busy).
  let requested = $state(0);
  let settled = $state(0);
  const vectorizing = $derived(requested !== settled);
  let dragging = $state(false);

  // Pre-processing tab (docs/UI.md §3.1): inspections of the last vectorization's analysis,
  // made only while the tab is open.
  let panel = $state<'simple' | 'preprocessing'>('simple');
  /** Image and options of the last result: the analysis the worker holds. */
  let analyzed = $state.raw<{ image: ImageData; options: Options } | null>(null);
  let filter = $state<FilterId>('shapes');
  let view = $state<View>(FILTERS.find((f) => f.id === 'shapes')!.views[0]!);
  let layerOpacity = $state(1);
  let dimImage = $state(true);
  let report = $state.raw<ReportResult | null>(null);
  let layerResult = $state.raw<Omit<LayerResult, 'data'> | null>(null);
  let overlay = $state.raw<Overlay | null>(null);
  let shapes = $state.raw<ShapeList | null>(null);
  let shownKinds = $state(Object.fromEntries(SHAPE_KINDS.map((k) => [k, true])) as Record<ShapeKind, boolean>);
  let selectedShape = $state.raw<BaseShape | null>(null);
  let zoneSettings = $state<ZoneSettings>({ ...DEFAULT_ZONE_SETTINGS });
  let inspecting = $state(0);
  let inspectError = $state<string | null>(null);

  // Busy states as shown: only once they have lasted a moment, so fast updates don't flicker.
  const busyVector = new Delayed(() => vectorizing);
  const busyAnalysis = new Delayed(() => vectorizing || inspecting > 0);
  const busyLabel = $derived.by(() => {
    if (panel === 'preprocessing') return busyAnalysis.current ? t('viewer.updating') : null;
    if (!busyVector.current) return null;
    return svg ? t('viewer.updating') : t('app.working');
  });

  // Dimming helps read vectors over the image; a map or a before/after split reads best without.
  $effect(() => {
    dimImage = view === 'shapes';
  });

  function inspectionFailed(e: unknown) {
    if (e instanceof SupersededError) return;
    inspectError = e instanceof Error ? e.message : String(e);
  }

  $effect(() => {
    const a = analyzed;
    if (panel !== 'preprocessing' || !a) return;
    untrack(() => inspecting++);
    engine
      .report(a.image, a.options)
      .then((r) => {
        if (analyzed === a) report = r;
      }, inspectionFailed)
      .finally(() => inspecting--);
  });

  // The view of the selected filter: a map (or the image with the filter applied), the base
  // shapes as vectors, or the similar-color zones.
  $effect(() => {
    const a = analyzed;
    const kind = view;
    const zones = $state.snapshot(zoneSettings);
    if (panel !== 'preprocessing' || !a) return;
    if (kind === 'original') {
      overlay = null;
      layerResult = null;
      shapes = null;
      return;
    }
    untrack(() => inspecting++);
    inspectError = null;
    if (kind === 'shapes') {
      overlay = null;
      layerResult = null;
      engine
        .shapes(a.image, a.options)
        .then((res) => {
          if (analyzed !== a || view !== kind) return;
          shapes = res.shapes;
          // Follow the selected shape into the new list.
          if (selectedShape) {
            const s = selectedShape;
            selectedShape =
              res.shapes.shapes.find((x) => x.kind === s.kind && Math.hypot(x.x - s.x, x.y - s.y) < 1) ?? null;
          }
        }, inspectionFailed)
        .finally(() => inspecting--);
      return;
    }
    shapes = null;
    const request = kind === 'zones' ? engine.zones(a.image, a.options, zones) : engine.layer(a.image, a.options, kind);
    request
      .then(({ info, data, ms, memory }) => {
        if (analyzed !== a || view !== kind) return;
        layerResult = { info, ms, memory };
        overlay = {
          kind,
          image: render(info, data),
          cover: coverage(info),
          tiles: info.cell > 1,
          label: t(`pre.views.${kind}.label`),
        };
      }, inspectionFailed)
      .finally(() => inspecting--);
  });

  async function openBlob(blob: Blob, name: string) {
    try {
      const loaded = await loadImage(blob, name);
      if (image) URL.revokeObjectURL(image.url);
      image = loaded;
      // The result of the previous image no longer applies, not even as a stale preview.
      svg = null;
      stats = null;
      palette = null;
      corners = [];
      guides = [];
      selectedCorner = null;
      analyzed = null;
      report = null;
      overlay = null;
      layerResult = null;
      shapes = null;
      selectedShape = null;
      if (loaded.pixels.width !== loaded.originalWidth) {
        toast.info(t('app.downscaled', { width: loaded.pixels.width, height: loaded.pixels.height }));
      }
    } catch {
      toast.error(t('app.invalidImage'));
    }
  }

  async function openFile() {
    const file = await pickImage();
    if (file) await openBlob(file, file.name);
  }

  async function pasteFromClipboard() {
    try {
      for (const item of await navigator.clipboard.read()) {
        const type = item.types.find((ty) => ty.startsWith('image/'));
        if (type) return openBlob(await item.getType(type), 'clipboard.png');
      }
      toast.error(t('app.invalidImage'));
    } catch (e) {
      toast.error(String(e));
    }
  }

  async function openExample() {
    const res = await fetch('./samples/example.svg');
    await openBlob(await res.blob(), 'example.svg');
  }

  // Re-vectorize (debounced) whenever the image or an option changes.
  $effect(() => {
    const img = image;
    const opts = $state.snapshot(options);
    if (!img) return;
    const request = untrack(() => ++requested);
    const timer = setTimeout(async () => {
      try {
        const sent = { ...opts, maxPixels: analysisCap(opts.quality) };
        const res = await engine.vectorize(img.pixels, sent);
        // A result of the previous image: the request for the new one follows.
        if (img !== image) return;
        analyzed = { image: img.pixels, options: sent };
        svg = res.output.svg;
        stats = res.output.stats;
        palette = res.output.palette;
        corners = res.output.corners;
        guides = res.output.guides;
        // Follow the selected corner into the new result.
        if (selectedCorner) selectedCorner = findCorner(corners, selectedCorner);
        ms = res.ms;
        if (request === requested) settled = request;
      } catch (e) {
        // A newer request replaced this one, or follows it: its outcome is the one that counts.
        if (e instanceof SupersededError || request !== requested) return;
        settled = request;
        toast.error(t('app.error', { message: e instanceof Error ? e.message : String(e) }));
      }
    }, 120);
    return () => clearTimeout(timer);
  });

  function toggleCorner(k: CornerInfo) {
    editCorners(options, targets(corners, k, cornerGroup), { sharp: !k.sharp, radius: null });
  }

  function setCornerRadius(k: CornerInfo, radius: number) {
    const change = radius < 0.05 ? { sharp: true, radius: null } : { sharp: false, radius };
    editCorners(options, targets(corners, k, cornerGroup), change);
  }

  async function exportSvg() {
    if (!svg || !image) return;
    if (await saveText(svg, `${baseName(image.name)}.svg`, 'image/svg+xml')) toast.success(t('app.saved'));
  }

  async function copySvg() {
    if (!svg) return;
    await navigator.clipboard.writeText(svg);
    toast.success(t('app.copied'));
  }

  function onPaste(e: ClipboardEvent) {
    const file = [...(e.clipboardData?.files ?? [])].find((f) => f.type.startsWith('image/'));
    if (file) {
      e.preventDefault();
      void openBlob(file, file.name || 'clipboard.png');
    }
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    dragging = false;
    const file = [...(e.dataTransfer?.files ?? [])].find((f) => ACCEPTED_TYPES.includes(f.type));
    if (file) void openBlob(file, file.name);
    else toast.error(t('app.invalidImage'));
  }

  function onKeydown(e: KeyboardEvent) {
    const mod = e.ctrlKey || e.metaKey;
    if (e.key === 'Escape') selectedCorner = null;
    if (mod && e.key === 'o') {
      e.preventDefault();
      void openFile();
    } else if (mod && e.key === 's') {
      e.preventDefault();
      void exportSvg();
    }
  }

  const size = (n: number) =>
    n < 1024 ? t('app.bytes', { value: n }) : t('app.kilobytes', { value: decimal(n / 1024) });
</script>

<svelte:window
  onpaste={onPaste}
  onkeydown={onKeydown}
  ondragover={(e) => {
    e.preventDefault();
    dragging = true;
  }}
  ondragleave={(e) => {
    if (!e.relatedTarget) dragging = false;
  }}
  ondrop={onDrop}
/>

<ModeWatcher />
<Toaster position="bottom-right" richColors />

<div class="flex h-screen flex-col bg-background text-foreground">
  <!-- Header -->
  <header class="flex h-14 shrink-0 items-center gap-2 border-b px-4">
    <img src="./favicon.svg" alt="" class="size-7" />
    <h1 class="mr-4 text-base font-semibold tracking-tight">OpenVectorizer</h1>
    <Button variant="outline" size="sm" onclick={openFile} title="Ctrl+O"><FolderOpen /> {t('app.open')}</Button>
    <Button variant="ghost" size="sm" onclick={pasteFromClipboard} title="Ctrl+V">
      <ClipboardPaste />
      {t('app.paste')}
    </Button>
    <div class="flex-1"></div>
    <Button variant="ghost" size="icon" aria-label={t('app.toggleTheme')} onclick={toggleMode}>
      <Sun class="dark:hidden" /><Moon class="hidden dark:block" />
    </Button>
    <div class="flex">
      <Button size="sm" class="rounded-r-none" disabled={!svg} onclick={exportSvg} title="Ctrl+S">
        <Download />
        {t('app.exportSvg')}
      </Button>
      <DropdownMenu.Root>
        <DropdownMenu.Trigger disabled={!svg}>
          {#snippet child({ props })}
            <Button
              {...props}
              size="sm"
              class="rounded-l-none border-l border-l-white/20 px-2"
              aria-label={t('app.exportOptions')}
            >
              <ChevronDown />
            </Button>
          {/snippet}
        </DropdownMenu.Trigger>
        <DropdownMenu.Content align="end">
          <DropdownMenu.Item onclick={exportSvg}><Download /> {t('app.exportSvg')}</DropdownMenu.Item>
          <DropdownMenu.Item onclick={copySvg}><Copy /> {t('app.copySvg')}</DropdownMenu.Item>
        </DropdownMenu.Content>
      </DropdownMenu.Root>
    </div>
  </header>

  <div class="flex min-h-0 flex-1 flex-col md:flex-row">
    <!-- Main area -->
    <main class="relative min-h-0 min-w-0 flex-1">
      {#if image}
        <Viewer
          rasterUrl={image.url}
          {svg}
          width={image.pixels.width}
          height={image.pixels.height}
          {corners}
          {showCorners}
          bind:selectedCorner
          onToggleCorner={toggleCorner}
          onSetCornerRadius={setCornerRadius}
          {guides}
          {showGuides}
          onToggleGuide={(g) => toggleGuide(options, g)}
          inspection={panel === 'preprocessing'
            ? {
                overlay,
                shapes: view === 'shapes' ? shapes : null,
                shownKinds,
                selectedShape,
                onSelectShape: (s: BaseShape | null) => (selectedShape = s),
                opacity: layerOpacity,
                dim: dimImage,
              }
            : null}
          busy={busyLabel}
        />
      {:else}
        <div class="flex h-full items-center justify-center p-8">
          <button
            type="button"
            onclick={openFile}
            class="flex w-full max-w-xl flex-col items-center gap-4 rounded-2xl border-2 border-dashed p-12 text-center transition-colors hover:border-primary hover:bg-muted/50"
          >
            <ImagePlus class="size-12 text-muted-foreground" />
            <span class="text-xl font-semibold">{t('app.dropTitle')}</span>
            <span class="text-sm text-muted-foreground">{t('app.dropHint')}</span>
          </button>
        </div>
        <div class="absolute bottom-6 flex w-full justify-center">
          <Button variant="link" onclick={openExample}>{t('app.tryExample')}</Button>
        </div>
      {/if}

      {#if dragging}
        <div
          class="pointer-events-none absolute inset-3 z-20 flex items-center justify-center rounded-2xl border-2 border-dashed border-primary bg-primary/10"
        >
          <span class="text-lg font-semibold">{t('app.dropTitle')}</span>
        </div>
      {/if}
    </main>

    <!-- Panels: simple settings, and the advanced tab of each pipeline step (docs/UI.md) -->
    <aside
      class="max-h-[45vh] w-full shrink-0 overflow-y-auto border-t md:max-h-none md:w-80 md:border-t-0 md:border-l"
    >
      <Tabs.Root
        value={panel}
        onValueChange={(v) => (panel = v === 'preprocessing' ? 'preprocessing' : 'simple')}
        class="gap-0"
      >
        <div class="sticky top-0 z-10 border-b bg-background p-2">
          <Tabs.List class="w-full" aria-label={t('tabs.label')}>
            <Tabs.Trigger value="simple">{t('tabs.simple')}</Tabs.Trigger>
            <Tabs.Trigger value="preprocessing">{t('tabs.preprocessing')}</Tabs.Trigger>
          </Tabs.List>
        </div>
        <Tabs.Content value="simple">
          <SettingsPanel
            bind:options
            {palette}
            {stats}
            {corners}
            bind:showCorners
            bind:selectedCorner
            bind:cornerGroup
            {guides}
            bind:showGuides
          />
        </Tabs.Content>
        <Tabs.Content value="preprocessing">
          {#if image}
            <PreprocessingPanel
              bind:options
              {report}
              bind:selected={filter}
              bind:view
              bind:opacity={layerOpacity}
              bind:dim={dimImage}
              {layerResult}
              {shapes}
              bind:shownKinds
              bind:selectedShape
              bind:zoneSettings
              loading={busyAnalysis.current}
              error={inspectError}
            />
          {:else}
            <p class="p-4 text-xs text-muted-foreground">{t('pre.noImage')}</p>
          {/if}
        </Tabs.Content>
      </Tabs.Root>
    </aside>
  </div>

  <!-- Status bar -->
  <footer class="flex h-8 shrink-0 items-center gap-4 border-t px-4 text-xs text-muted-foreground tabular-nums">
    {#if image}
      <span>{image.name}</span>
      <span>{image.pixels.width}×{image.pixels.height} px</span>
      <!-- Live region: announces when a vectorization starts and what it gave. -->
      <span class="flex items-center gap-1" role="status" aria-live="polite">
        {#if busyVector.current}
          <Loader2 class="size-3 animate-spin text-primary" aria-hidden="true" />
          {svg ? t('app.updating') : t('app.working')}
        {:else if stats}
          → {t('app.shapes', { count: stats.pathCount })} · {size(stats.bytes)} · {Math.round(ms)} ms
        {/if}
      </span>
    {:else}
      <span>{t('app.privacy')}</span>
    {/if}
  </footer>
</div>
