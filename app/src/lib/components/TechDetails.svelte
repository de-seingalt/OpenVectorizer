<script lang="ts">
  // A "Technical details" fold (docs/UI.md §8): figures, timings and method explanations, closed
  // by default; the global "Show technical details" switch opens every fold.
  import { ChevronRight } from '@lucide/svelte';
  import type { Snippet } from 'svelte';
  import * as Collapsible from '$lib/components/ui/collapsible';
  import { t } from '$lib/i18n';
  import { prefs } from '$lib/prefs.svelte';

  let { label = t('tech.title'), children }: { label?: string; children: Snippet } = $props();

  // Follows the global switch; a click opens or closes this fold alone until the switch changes.
  let open = $derived(prefs.technical);
</script>

<Collapsible.Root {open} onOpenChange={(v) => (open = v)} data-tech>
  <Collapsible.Trigger
    class="flex items-center gap-1 rounded-sm text-xs text-muted-foreground hover:text-foreground focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:outline-none"
  >
    <ChevronRight class="size-3.5 transition-transform {open ? 'rotate-90' : ''}" aria-hidden="true" />
    {label}
  </Collapsible.Trigger>
  <Collapsible.Content class="mt-2 flex flex-col gap-2 text-xs text-muted-foreground">
    {@render children()}
  </Collapsible.Content>
</Collapsible.Root>
