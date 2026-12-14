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
    Languages,
  } from '@lucide/svelte';
  import { ModeWatcher, toggleMode } from 'mode-watcher';
  import { toast } from 'svelte-sonner';
  import { untrack } from 'svelte';
  import DetectionPanel from '$lib/components/DetectionPanel.svelte';
  import PreprocessingPanel from '$lib/components/PreprocessingPanel.svelte';
  import RetouchPanel, { type RetouchSection } from '$lib/components/RetouchPanel.svelte';
  import VectorPanel from '$lib/components/VectorPanel.svelte';
  import SettingsPanel from '$lib/components/SettingsPanel.svelte';
  import Viewer from '$lib/components/Viewer.svelte';
  import { Button } from '$lib/components/ui/button';
  import * as DropdownMenu from '$lib/components/ui/dropdown-menu';
  import { Toaster } from '$lib/components/ui/sonner';
  import * as Tabs from '$lib/components/ui/tabs';
  import { coverage, render, type Overlay } from '$lib/analysis';
  import {
    FILTERS,
    RASTER_TABS,
    SCRIPTS,
    VECTOR_TABS,
    isRasterTab,
    type ExpertTab,
    type FilterId,
    type OverviewMap,
    type ShapeKind,
    type View,
  } from '$lib/filters';
  import { vectorView, type VectorSection } from '$lib/vector';
  import type { Rect } from '$lib/components/Viewer.svelte';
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
    type GridFit,
    type GuideItem,
    type GuideSet,
    type ItemKind,
    type Stats,
    type ZoneSettings,
  } from '$lib/engine';
  import { Delayed } from '$lib/delayed.svelte';
  import { decimal, i18n, locales, setLocale, t } from '$lib/i18n';
  import { ACCEPTED_TYPES, baseName, loadImage, type LoadedImage } from '$lib/image';
  import { defaultHq, pickImage, saveText } from '$lib/platform';

  const engine = new Engine();

  let image = $state<LoadedImage | null>(null);
  // HQ is on by default in the desktop app (docs/UI.md §2).
  let options = $state<Options>({ ...structuredClone(DEFAULT_OPTIONS), hq: defaultHq() });
  let svg = $state<string | null>(null);
  let stats = $state<Stats | null>(null);
  let palette = $state<Palette | null>(null);
  let corners = $state<CornerInfo[]>([]);
  let selectedCorner = $state<CornerInfo | null>(null);
  let cornerGroup = $state(true); // edits apply to the whole group of the corner
  let guides = $state<Guide[]>([]);
  let ms = $state(0);
  // Vectorization requests, numbered: busy until the latest one has given a result or failed
  // (a result of an earlier one is shown meanwhile, still as busy).
  let requested = $state(0);
  let settled = $state(0);
  const vectorizing = $derived(requested !== settled);
  let dragging = $state(false);

  // Three modes (docs/UI.md §9): Simple, Retouch (the hand edits; the only mode where the preview
  // is interactive) and Expert, whose tabs are the raster analyses, then the vector ones.
  type Mode = 'simple' | 'retouch' | 'expert';
  let mode = $state<Mode>('simple');
  let expertTab = $state<ExpertTab>('preparation');
  const rasterTab = $derived(mode === 'expert' && isRasterTab(expertTab) ? expertTab : null);
  const vectorTab = $derived(mode === 'expert' && !isRasterTab(expertTab) ? expertTab : null);
  let retouchSection = $state<RetouchSection | ''>('');
  /** Image and options of the last result: the analysis the worker holds. */
  let analyzed = $state.raw<{ image: ImageData; options: Options } | null>(null);
  // A raster tab opens with every section closed: the original (the Overview: every guide).
  let preFilter = $state<FilterId | null>(null);
  let preView = $state<View>('original');
  let detFilter = $state<FilterId | null>(null);
  let detView = $state<View>('original');
  let vectorSection = $state<VectorSection | null>(null);
  const vview = $derived(vectorView(vectorTab ? vectorSection : null));
  /** Opens an Expert tab with its sections closed. */
  function openTab(tab: ExpertTab) {
    expertTab = tab;
    detFilter = null;
    detView = tab === 'overview' ? 'guides' : 'original';
    vectorSection = null;
    selectedGuide = null;
  }
  const view = $derived<View>(
    rasterTab === 'preparation' ? preView : rasterTab ? detView : 'layer' in vview ? vview.layer : 'original',
  );
  let layerOpacity = $state(1);
  // Dimming helps read vectors over the image; a map or a before/after split reads best without.
  let dimImage = $state(false);
  let report = $state.raw<ReportResult | null>(null);
  let layerResult = $state.raw<Omit<LayerResult, 'data'> | null>(null);
  let overlay = $state.raw<Overlay | null>(null);
  let guideSet = $state.raw<GuideSet | null>(null);
  let minRelevance = $state<(number | null)[]>(SCRIPTS.map(() => null));
  let hiddenKinds = $state<Partial<Record<ShapeKind, boolean>>>({});
  let selectedGuide = $state.raw<GuideItem | null>(null);
  let zoneSettings = $state<ZoneSettings>({ ...DEFAULT_ZONE_SETTINGS });
  let drawingSquare = $state(false);
  let square = $state.raw<{ rect: Rect; fit: GridFit | null } | null>(null);
  let inspecting = $state(0);
  let inspectError = $state<string | null>(null);
  /** The preview shows the analysis (a map, or the guides over the image) rather than the result. */
  const inspected = $derived(rasterTab !== null || 'layer' in vview);
  /** A raster tab whose sections find guides (not Preparation). */
  const guideTab = $derived(rasterTab !== null && rasterTab !== 'preparation' ? rasterTab : null);
  // Scripts hidden in the Overview, and the kinds of guides each one draws.
  let hiddenScripts = $state<Partial<Record<(typeof SCRIPTS)[number], boolean>>>({});
  /** The map under the guides of the Overview; `null`: the processed image. */
  let overviewMap = $state<OverviewMap | null>(null);
  const SCRIPT_KINDS: Record<(typeof SCRIPTS)[number], ItemKind[]> = {
    edges: ['chain'],
    shapes: ['segment', 'arc', 'circle', 'ellipse'],
    strokes: ['stroke', 'spot'],
    grid: ['gridLine'],
  };
  const hiddenGuides = $derived.by(() => {
    const hidden: Partial<Record<string, boolean>> = { ...hiddenKinds };
    if (rasterTab === 'overview')
      for (const x of SCRIPTS) if (hiddenScripts[x]) for (const k of SCRIPT_KINDS[x]) hidden[k] = true;
    return hidden;
  });
  const pixelArt = $derived(report?.report.pixelArt ?? null);
  /** The script whose guides are shown (none: the overview, every script). */
  const script = $derived.by(() => {
    if (!guideTab || view !== 'guides') return null;
    return FILTERS.find((f) => f.id === detFilter)?.script ?? null;
  });

  // Busy states as shown: only once they have lasted a moment, so fast updates don't flicker.
  const busyVector = new Delayed(() => vectorizing);
  const busyAnalysis = new Delayed(() => vectorizing || inspecting > 0);
  const busyLabel = $derived.by(() => {
    if (inspected) return busyAnalysis.current ? t('viewer.updating') : null;
    if (!busyVector.current) return null;
    return svg ? t('viewer.updating') : t('app.working');
  });

  function inspectionFailed(e: unknown) {
    if (e instanceof SupersededError) return;
    inspectError = e instanceof Error ? e.message : String(e);
  }

  $effect(() => {
    const a = analyzed;
    if (mode !== 'expert' || !a) return;
    untrack(() => inspecting++);
    engine
      .report(a.image, a.options)
      .then((r) => {
        if (analyzed === a) report = r;
      }, inspectionFailed)
      .finally(() => inspecting--);
  });

  // The guides of the Guide detection step, with their relevance.
  $effect(() => {
    const a = analyzed;
    if (!guideTab || !a) return;
    untrack(() => inspecting++);
    engine
      .guides(a.image, a.options)
      .then((set) => {
        if (analyzed !== a) return;
        guideSet = set;
        // Follow the selected guide into the new set.
        const s = untrack(() => selectedGuide);
        if (s) {
          selectedGuide = set.guides.find((g) => g.kind === s.kind && Math.hypot(g.x - s.x, g.y - s.y) < 1) ?? null;
        }
      }, inspectionFailed)
      .finally(() => inspecting--);
  });

  /** The prepared image: the output of Preparation, which the later raster tabs read (§9.3). */
  const prepared = $derived<View>(pixelArt ? 'pixelArt' : 'cleaned');
  /**
   * The raster under the view: a map of the analysis (or the image with the filter applied); for
   * guides, the image their script reads (the overview: the processed image the vectorization
   * receives). A raster tab with no section open shows the prepared image (docs/UI.md §9.3).
   */
  const layerKind = $derived.by((): View | null => {
    if (view === 'original' && rasterTab) return prepared;
    if (view !== 'guides') return view;
    if (rasterTab === 'overview' && overviewMap) {
      const map = FILTERS.find((f) => f.id === overviewMap);
      if (map && !(pixelArt && map.skippedInPixelArt)) return map.view;
    }
    if (script === 'edges' || script === 'shapes' || script === 'strokes') return 'input';
    return prepared;
  });

  $effect(() => {
    const a = analyzed;
    const kind = layerKind;
    const zones = $state.snapshot(zoneSettings);
    if (!inspected || !a) return;
    if (kind === null || kind === 'original' || kind === 'guides') {
      overlay = null;
      layerResult = null;
      return;
    }
    untrack(() => inspecting++);
    inspectError = null;
    const request = kind === 'zones' ? engine.zones(a.image, a.options, zones) : engine.layer(a.image, a.options, kind);
    request
      .then(({ info, data, ms, memory }) => {
        if (analyzed !== a || layerKind !== kind) return;
        layerResult = { info, ms, memory };
        overlay = {
          kind,
          image: render(info, data),
          cover: coverage(info),
          // The analyzed image shows its own pixels: the reduction is visible.
          tiles: info.cell > 1 || kind === 'analyzed',
          label: t(`pre.views.${kind}.label`),
        };
      }, inspectionFailed)
      .finally(() => inspecting--);
  });

  /** The pixel-art grid drawn over the preview: the snapped or set one while tuning it. */
  const shownGrid = $derived.by((): GridFit | null => {
    if (rasterTab === 'preparation' && preFilter === 'pixelArt') return square?.fit ?? pixelArt?.grid ?? null;
    if (rasterTab === 'shapes' && detFilter === 'grid') return pixelArt?.grid ?? null;
    return null;
  });

  /** A rectangle drawn around one cell: the grid is snapped from it (the default action). */
  async function drawSquare(rect: Rect) {
    const img = image;
    if (!img) return;
    drawingSquare = false;
    square = { rect, fit: null };
    try {
      const guess = { cellWidth: rect.w, cellHeight: rect.h, offsetX: rect.x, offsetY: rect.y };
      const fit = await engine.snapGrid(img.pixels, $state.snapshot(options), guess);
      if (image !== img || square?.rect !== rect) return;
      square = { rect, fit };
      if (options.preprocessing.pixelArt === 'off') options.preprocessing.pixelArt = 'auto';
      options.preprocessing.pixelGrid = { ...fit.spec };
    } catch (e) {
      inspectionFailed(e);
    }
  }

  /** The rectangle as drawn becomes the grid. */
  function keepSquare() {
    if (!square) return;
    const { rect } = square;
    options.preprocessing.pixelGrid = { cellWidth: rect.w, cellHeight: rect.h, offsetX: rect.x, offsetY: rect.y };
  }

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
      guideSet = null;
      selectedGuide = null;
      square = null;
      drawingSquare = false;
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
        const sent = opts;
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

  const localeName = $derived(locales.find((l) => l.code === i18n.locale)?.name ?? i18n.locale);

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
    <DropdownMenu.Root>
      <DropdownMenu.Trigger>
        {#snippet child({ props })}
          <Button {...props} variant="ghost" size="icon" aria-label={t('language.label')} title={localeName}>
            <Languages />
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
          showCorners={(mode === 'retouch' && retouchSection === 'corners') ||
            (vectorTab !== null && 'corners' in vview && vview.corners)}
          bind:selectedCorner
          onToggleCorner={toggleCorner}
          onSetCornerRadius={setCornerRadius}
          guides={mode === 'retouch'
            ? guides
            : 'guides' in vview
              ? guides.filter((g) => vview.guides.includes(g.kind))
              : []}
          showGuides={(mode === 'retouch' && retouchSection === 'guides') ||
            (vectorTab !== null && 'guides' in vview && vview.guides.length > 0)}
          onToggleGuide={(g) => toggleGuide(options, g)}
          interactive={mode === 'retouch'}
          inspection={inspected
            ? {
                overlay,
                guides:
                  guideTab && view === 'guides' && guideSet
                    ? {
                        set: guideSet,
                        script,
                        min: SCRIPTS.map((_, i) => minRelevance[i] ?? guideSet!.autoMinRelevance[i] ?? 0),
                        hidden: hiddenGuides,
                        selected: selectedGuide,
                        onSelect: (g: GuideItem | null) => (selectedGuide = g),
                      }
                    : null,
                grid: shownGrid,
                square:
                  rasterTab === 'preparation' && preFilter === 'pixelArt'
                    ? { active: drawingSquare, rect: square?.rect ?? null, onDraw: drawSquare }
                    : null,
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

    <!-- Panels: the three modes, and in Expert the raster and vector tabs (docs/UI.md §9) -->
    <aside
      class="max-h-[45vh] w-full shrink-0 overflow-y-auto border-t md:max-h-none md:w-80 md:border-t-0 md:border-l"
    >
      <div class="sticky top-0 z-10 flex flex-col gap-2 border-b bg-background p-2">
        <Tabs.Root
          value={mode}
          onValueChange={(v) => {
            mode = v === 'retouch' || v === 'expert' ? v : 'simple';
            if (mode !== 'retouch') selectedCorner = null;
          }}
        >
          <Tabs.List class="w-full" aria-label={t('modes.label')}>
            <Tabs.Trigger value="simple">{t('modes.simple')}</Tabs.Trigger>
            <Tabs.Trigger value="retouch">{t('modes.retouch')}</Tabs.Trigger>
            <Tabs.Trigger value="expert">{t('modes.expert')}</Tabs.Trigger>
          </Tabs.List>
        </Tabs.Root>
        {#if mode === 'expert'}
          <Tabs.Root value={expertTab} onValueChange={(v) => openTab(v as ExpertTab)} class="gap-1" data-expert-tabs>
            {#each [['raster', RASTER_TABS], ['vector', VECTOR_TABS]] as const as [group, tabs] (group)}
              <div class="flex flex-col">
                <span
                  id="expert-{group}"
                  class="px-1.5 text-[0.65rem] leading-4 font-medium tracking-wide text-muted-foreground uppercase"
                >
                  {t(`expert.group.${group}`)}
                </span>
                <Tabs.List
                  variant="line"
                  class="h-auto w-full flex-wrap justify-start gap-0 p-0 group-data-horizontal/tabs:h-auto"
                  aria-labelledby="expert-{group}"
                  data-group={group}
                >
                  {#each tabs as tab (tab)}
                    <Tabs.Trigger value={tab} class="h-6 flex-none px-1.5 text-xs">
                      {t(`expert.tab.${tab}`)}
                    </Tabs.Trigger>
                  {/each}
                </Tabs.List>
              </div>
            {/each}
          </Tabs.Root>
        {/if}
      </div>
      {#if mode === 'simple'}
        <SettingsPanel bind:options {palette} {stats} />
      {:else if mode === 'retouch'}
        <RetouchPanel
          bind:options
          {palette}
          {stats}
          {corners}
          bind:selectedCorner
          bind:cornerGroup
          {guides}
          bind:open={retouchSection}
        />
      {:else if !image}
        <p class="p-4 text-xs text-muted-foreground">{t('pre.noImage')}</p>
      {:else if rasterTab === 'preparation'}
        <PreprocessingPanel
          bind:options
          {report}
          bind:selected={preFilter}
          bind:view={preView}
          bind:opacity={layerOpacity}
          bind:dim={dimImage}
          {layerResult}
          bind:drawingSquare
          {square}
          onKeepSquare={keepSquare}
          loading={busyAnalysis.current}
          error={inspectError}
        />
      {:else if rasterTab}
        {#key rasterTab}
          <DetectionPanel
            tab={rasterTab}
            bind:options
            {report}
            bind:selected={detFilter}
            bind:view={detView}
            bind:opacity={layerOpacity}
            bind:dim={dimImage}
            {layerResult}
            {guideSet}
            bind:minRelevance
            bind:hiddenKinds
            bind:hiddenScripts
            bind:overviewMap
            bind:selectedGuide
            bind:zoneSettings
            loading={busyAnalysis.current}
            error={inspectError}
          />
        {/key}
      {:else if vectorTab}
        {#key vectorTab}
          <VectorPanel
            tab={vectorTab}
            bind:options
            {stats}
            {palette}
            {report}
            {guides}
            bind:open={vectorSection}
            {layerResult}
            bind:opacity={layerOpacity}
            bind:dim={dimImage}
            loading={busyAnalysis.current}
            error={inspectError}
          />
        {/key}
      {/if}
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
          {#if stats.memoryPixels > 0}
            · <span data-memory-reduced>
              {t('app.memoryReduced', { pixels: (stats.memoryPixels / 1e6).toFixed(1) })}
            </span>
          {/if}
        {/if}
      </span>
    {:else}
      <span>{t('app.privacy')}</span>
    {/if}
  </footer>
</div>
