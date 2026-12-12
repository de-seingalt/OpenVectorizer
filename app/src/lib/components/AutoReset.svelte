<script lang="ts">
  // A setting's automatic state (docs/UI.md §2): an "Auto" mark with the value the engine
  // chose, which becomes a reset control once the setting is changed by hand.
  import { RotateCcw } from '@lucide/svelte';
  import { Button } from '$lib/components/ui/button';
  import { t } from '$lib/i18n';

  let {
    manual,
    value = '',
    setting,
    onReset,
    quiet = false,
  }: {
    /** The setting was changed by hand. */
    manual: boolean;
    /** The automatic value, as shown (empty: not known yet). */
    value?: string;
    /** Name of the setting, for the reset control's accessible name. */
    setting: string;
    onReset: () => void;
    /** A light mark: "Auto" alone, the value in its tooltip (docs/UI.md §8). */
    quiet?: boolean;
  } = $props();
</script>

{#if manual}
  <Button
    variant="ghost"
    size="xs"
    class="h-5 px-1.5 text-xs text-primary"
    aria-label={t('auto.resetLabel', { setting })}
    title={value ? t('auto.resetTo', { value }) : t('auto.reset')}
    onclick={onReset}
    data-auto-reset
  >
    <RotateCcw />
    {t('auto.reset')}
  </Button>
{:else if quiet}
  <span
    class="text-[0.7rem] leading-none text-muted-foreground"
    title={value ? t('auto.withValue', { value }) : t('auto.hint')}
    data-auto
  >
    {t('auto.label')}
  </span>
{:else}
  <span
    class="rounded-sm bg-muted px-1.5 py-0.5 text-[0.7rem] leading-none text-muted-foreground"
    title={t('auto.hint')}
    data-auto
  >
    {value ? t('auto.withValue', { value }) : t('auto.label')}
  </span>
{/if}
