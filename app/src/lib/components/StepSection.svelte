<script lang="ts">
  // One section of a step tab (docs/UI.md §8): its name, its switch (or an "always on" mark) and a
  // status in plain words; opened, its content. Goes inside an `Accordion.Root type="single"`:
  // one section open at a time, and a click on an open section's header closes it.
  import { Check } from '@lucide/svelte';
  import type { Snippet } from 'svelte';
  import * as Accordion from '$lib/components/ui/accordion';
  import { Switch } from '$lib/components/ui/switch';
  import { t } from '$lib/i18n';

  let {
    id,
    name,
    status = '',
    open,
    manual = false,
    stale = false,
    dimmed = false,
    toggle = null,
    alwaysOn = null,
    children,
  }: {
    id: string;
    name: string;
    status?: string;
    open: boolean;
    /** Changed by hand: a dot after the status. */
    manual?: boolean;
    /** The results on screen are being updated. */
    stale?: boolean;
    /** Not used (e.g. in pixel-art mode): faded while closed. */
    dimmed?: boolean;
    /** The section's on/off switch. */
    toggle?: { checked: boolean; label: string; disabled?: boolean; onChange: (on: boolean) => void } | null;
    /** A section that cannot be turned off: why (shown in the tooltip of its check mark). */
    alwaysOn?: string | null;
    children: Snippet;
  } = $props();
</script>

<Accordion.Item
  value={id}
  class="rounded-lg border not-last:border-b {open ? 'border-primary/60' : ''} {dimmed && !open ? 'opacity-60' : ''}"
  data-filter={id}
  data-selected={open}
  data-skipped={dimmed}
>
  <div class="flex items-center gap-2 px-2">
    {#if toggle}
      <Switch
        aria-label={toggle.label}
        title={toggle.label}
        checked={toggle.checked}
        disabled={toggle.disabled}
        onCheckedChange={toggle.onChange}
      />
    {:else if alwaysOn !== null}
      <span class="flex w-8 shrink-0 justify-center text-muted-foreground" title={t('pre.alwaysOn', { why: alwaysOn })}>
        <Check class="size-4" aria-hidden="true" />
        <span class="sr-only">{t('pre.alwaysOnShort')}</span>
      </span>
    {/if}
    <div class="min-w-0 flex-1 {toggle || alwaysOn !== null ? '' : 'pl-1'}">
      <Accordion.Trigger class="items-center gap-2 py-2 hover:no-underline">
        <span class="flex min-w-0 flex-1 flex-col">
          <span class="text-sm font-medium">{name}</span>
          <span class="truncate text-xs font-normal text-muted-foreground" class:opacity-50={stale} data-status>
            {status}
          </span>
        </span>
        {#if manual}
          <span class="size-1.5 shrink-0 rounded-full bg-primary" title={t('auto.manual')}></span>
        {/if}
      </Accordion.Trigger>
    </div>
  </div>
  <Accordion.Content class="border-t px-3 pt-3 pb-3 [&_p:not(:last-child)]:mb-0">
    <!-- (Rendered only while open: the sections share element ids.) -->
    {#if open}
      <div class="flex flex-col gap-3" class:opacity-50={stale} data-stale={stale}>
        {@render children()}
      </div>
    {/if}
  </Accordion.Content>
</Accordion.Item>
