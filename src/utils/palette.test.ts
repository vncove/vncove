import { describe, it, expect } from 'vitest';
import { extractCoverPalette } from './palette';

describe('palette extraction', () => {
  it('returns default palette on null or empty url', async () => {
    const res = await extractCoverPalette(null);
    expect(res.dominant).toBeDefined();
    expect(res.ambientGlow).toContain('rgba');
  });

  it('handles empty string gracefully', async () => {
    const res = await extractCoverPalette('');
    expect(res.dominant).toBeDefined();
  });
});
