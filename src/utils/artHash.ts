import { toAssetUrl } from './paths';

/**
 * Compute a 64-bit difference hash (dHash) from a 9x8 grayscale thumbnail.
 * Returns a 16-char hex string, or null if the image cannot be decoded.
 */
export async function computeImageDHash(filePath: string): Promise<string | null> {
  const url = toAssetUrl(filePath);
  if (!url || typeof document === 'undefined') {
    return null;
  }

  return new Promise((resolve) => {
    const img = new Image();
    img.decoding = 'async';
    img.onload = () => {
      try {
        const w = 9;
        const h = 8;
        const canvas = document.createElement('canvas');
        canvas.width = w;
        canvas.height = h;
        const ctx = canvas.getContext('2d', { willReadFrequently: true });
        if (!ctx) {
          resolve(null);
          return;
        }
        ctx.drawImage(img, 0, 0, w, h);
        const { data } = ctx.getImageData(0, 0, w, h);
        let bits = 0n;
        let bitIdx = 0n;
        for (let y = 0; y < h; y++) {
          for (let x = 0; x < w - 1; x++) {
            const i1 = (y * w + x) * 4;
            const i2 = (y * w + x + 1) * 4;
            // Weight alpha so transparent sprite silhouettes compare cleanly too.
            const l1 = (data[i1] * 0.299 + data[i1 + 1] * 0.587 + data[i1 + 2] * 0.114) * (data[i1 + 3] / 255);
            const l2 = (data[i2] * 0.299 + data[i2 + 1] * 0.587 + data[i2 + 2] * 0.114) * (data[i2 + 3] / 255);
            if (l1 > l2) {
              bits |= 1n << bitIdx;
            }
            bitIdx += 1n;
          }
        }
        const hex = bits.toString(16).padStart(16, '0');
        resolve(hex);
      } catch {
        resolve(null);
      }
    };
    img.onerror = () => {
      resolve(null);
    };
    img.src = url;
  });
}

/** Number of differing bits between two 16-char hex dHashes (0..64). */
export function hammingDistanceHex(a: string, b: string): number {
  if (a.length !== 16 || b.length !== 16) return 64;
  let xor = BigInt(`0x${a}`) ^ BigInt(`0x${b}`);
  let count = 0;
  while (xor > 0n) {
    count += Number(xor & 1n);
    xor >>= 1n;
  }
  return count;
}
