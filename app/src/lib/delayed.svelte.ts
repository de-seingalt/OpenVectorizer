// A busy flag shown only once it has lasted a moment: fast updates don't flicker.

/** [taste] Delay before a busy state is shown, in milliseconds. */
export const BUSY_DELAY_MS = 150;

/**
 * Follows `source`, but turns on only after it has stayed on for `ms` milliseconds; turns off
 * at once. Must be created during a component's initialization (it owns an effect).
 */
export class Delayed {
  current = $state(false);

  constructor(source: () => boolean, ms = BUSY_DELAY_MS) {
    const on = $derived(source());
    $effect(() => {
      if (!on) {
        this.current = false;
        return;
      }
      const timer = setTimeout(() => (this.current = true), ms);
      return () => clearTimeout(timer);
    });
  }
}
