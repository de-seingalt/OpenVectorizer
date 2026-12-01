// Platform adapter: the only place that knows whether we run in Tauri or a plain browser.
import type { Quality } from './engine';
import { ACCEPTED_TYPES } from './image';

export const isTauri = (): boolean => '__TAURI_INTERNALS__' in globalThis;

/**
 * Largest number of pixels the engine analyses for a quality mode (docs/ALGORITHME.md §12.5):
 * 0 keeps the engine's web caps (1, 4 and 8 Mi px); the desktop app, with more memory and
 * computing power, doubles them.
 */
export function analysisCap(quality: Quality): number {
  if (!isTauri()) return 0;
  const MI = 1 << 20;
  return { fast: 2 * MI, balanced: 8 * MI, precise: 16 * MI }[quality];
}

const EXTENSIONS = ['png', 'jpg', 'jpeg', 'webp', 'gif', 'bmp', 'avif', 'svg'];

/** Ask the user for an image. Resolves to null if cancelled. */
export async function pickImage(): Promise<File | null> {
  if (isTauri()) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const { readFile } = await import('@tauri-apps/plugin-fs');
    const path = await open({ multiple: false, filters: [{ name: 'Images', extensions: EXTENSIONS }] });
    if (typeof path !== 'string') return null;
    const bytes = await readFile(path);
    const name = path.split(/[\\/]/).pop() ?? 'image';
    return new File([bytes], name, { type: mimeFromName(name) });
  }
  return new Promise((resolve) => {
    const input = document.createElement('input');
    input.type = 'file';
    input.accept = ACCEPTED_TYPES.join(',');
    input.onchange = () => resolve(input.files?.[0] ?? null);
    input.oncancel = () => resolve(null);
    input.click();
  });
}

/** Save text content. Returns false if the user cancelled. */
export async function saveText(content: string, suggestedName: string, mime: string): Promise<boolean> {
  if (isTauri()) {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const { writeTextFile } = await import('@tauri-apps/plugin-fs');
    const ext = suggestedName.split('.').pop() ?? 'svg';
    const path = await save({ defaultPath: suggestedName, filters: [{ name: ext.toUpperCase(), extensions: [ext] }] });
    if (!path) return false;
    await writeTextFile(path, content);
    return true;
  }
  const url = URL.createObjectURL(new Blob([content], { type: mime }));
  const a = document.createElement('a');
  a.href = url;
  a.download = suggestedName;
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 10_000);
  return true;
}

export function mimeFromName(name: string): string {
  const ext = name.split('.').pop()?.toLowerCase() ?? '';
  if (ext === 'jpg' || ext === 'jpeg') return 'image/jpeg';
  if (ext === 'svg') return 'image/svg+xml';
  return `image/${ext}`;
}
