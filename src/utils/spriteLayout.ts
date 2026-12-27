import type { SpriteLayout } from '../types';

export function spriteLayout(notes?: string | null): SpriteLayout | undefined {
  const encoded = notes?.match(/SpriteLayout: ([^|]+)/)?.[1];
  if (!encoded) return;
  const pair = (v: unknown): v is [number, number] =>
    Array.isArray(v) && v.length === 2 && v.every((n) => Number.isInteger(n) && Math.abs(n) <= 16384);
  try {
    const value = JSON.parse(encoded);
    if (!Array.isArray(value.offsets) || !value.offsets.length || !value.offsets.every(pair)) return;
    if (value.size != null && (!pair(value.size) || value.size.some((n: number) => n <= 0))) return;
    return { size: value.size, offsets: value.offsets, mirror: value.mirror === true };
  } catch {
    return;
  }
}

export function appearanceSource(notes?: string | null) {
  return notes?.match(/Appearance: (Latest save|Reading history|Game default)/)?.[1];
}
