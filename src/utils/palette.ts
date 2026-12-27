/**
 * Palette extraction utility for Ambient Cover Lighting.
 * Samples pixels from an image to determine dominant hues,
 * generating balanced accent colors and ambient radial glow gradients.
 */

export interface CoverPalette {
  dominant: string;
  ambientGlow: string;
  subtleTint: string;
  isLight: boolean;
}

const DEFAULT_PALETTE: CoverPalette = {
  dominant: 'var(--accent, #1a5c52)',
  ambientGlow: 'rgba(26, 92, 82, 0.28)',
  subtleTint: 'rgba(26, 92, 82, 0.08)',
  isLight: false,
};

// In-memory cache to avoid recomputing palettes repeatedly
const paletteCache = new Map<string, CoverPalette>();

/**
 * Extracts a palette from an image URL using an offscreen HTML5 canvas.
 * Fails gracefully and returns a theme-matched fallback.
 */
export async function extractCoverPalette(imgUrl: string | null | undefined): Promise<CoverPalette> {
  if (!imgUrl) return DEFAULT_PALETTE;

  const cached = paletteCache.get(imgUrl);
  if (cached) return cached;

  if (typeof window === 'undefined' || typeof document === 'undefined') {
    return DEFAULT_PALETTE;
  }

  return new Promise((resolve) => {
    const img = new Image();
    img.crossOrigin = 'anonymous';

    const timeout = setTimeout(() => {
      resolve(DEFAULT_PALETTE);
    }, 1500);

    img.onload = () => {
      clearTimeout(timeout);
      try {
        const canvas = document.createElement('canvas');
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) {
          resolve(DEFAULT_PALETTE);
          return;
        }

        // Downscale to 32x32 for high performance and noise reduction
        const sampleSize = 32;
        canvas.width = sampleSize;
        canvas.height = sampleSize;
        ctx.drawImage(img, 0, 0, sampleSize, sampleSize);

        const imgData = ctx.getImageData(0, 0, sampleSize, sampleSize);
        const data = imgData.data;

        let totalR = 0;
        let totalG = 0;
        let totalB = 0;
        let countedPixels = 0;

        // Weight pixels by saturation so colorful tones beat muddy darks/whites
        let bestR = 26;
        let bestG = 92;
        let bestB = 82;
        let maxSaturation = -1;

        for (let i = 0; i < data.length; i += 4) {
          const r = data[i];
          const g = data[i + 1];
          const b = data[i + 2];
          const a = data[i + 3];

          // Skip transparent or near-black/near-white extremes
          if (a < 128) continue;
          const max = Math.max(r, g, b);
          const min = Math.min(r, g, b);
          const lum = (max + min) / 2;

          if (lum < 20 || lum > 240) continue;

          const sat = max === min ? 0 : (max - min) / (lum > 127 ? 510 - max - min : max + min);

          totalR += r;
          totalG += g;
          totalB += b;
          countedPixels++;

          if (sat > maxSaturation) {
            maxSaturation = sat;
            bestR = r;
            bestG = g;
            bestB = b;
          }
        }

        let r = bestR;
        let g = bestG;
        let b = bestB;

        if (countedPixels > 0 && maxSaturation < 0.15) {
          // If the image is largely monochromatic, use the average tone
          r = Math.round(totalR / countedPixels);
          g = Math.round(totalG / countedPixels);
          b = Math.round(totalB / countedPixels);
        }

        const isLight = (0.299 * r + 0.587 * g + 0.114 * b) > 160;

        const palette: CoverPalette = {
          dominant: `rgb(${r}, ${g}, ${b})`,
          ambientGlow: `rgba(${r}, ${g}, ${b}, 0.28)`,
          subtleTint: `rgba(${r}, ${g}, ${b}, 0.08)`,
          isLight,
        };

        paletteCache.set(imgUrl, palette);
        resolve(palette);
      } catch {
        resolve(DEFAULT_PALETTE);
      }
    };

    img.onerror = () => {
      clearTimeout(timeout);
      resolve(DEFAULT_PALETTE);
    };

    img.src = imgUrl;
  });
}

/**
 * Generate a consistent deterministic color palette class (palette-1 through palette-6)
 * based on the title string for games without cover art.
 */
export function getTitlePalette(title: string): string {
  const hash = (title || '').split('').reduce((acc, c) => acc + c.charCodeAt(0), 0);
  return `palette-${(hash % 6) + 1}`;
}
