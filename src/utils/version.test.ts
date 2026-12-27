import { describe, it, expect } from 'vitest';
import { isPlausibleVersion, isPlausibleRemoteVersion } from './version';

describe('version utils', () => {
  it('identifies plausible version strings', () => {
    expect(isPlausibleVersion('v1.0.0')).toBe(true);
    expect(isPlausibleVersion('0.17.91')).toBe(true);
    expect(isPlausibleVersion('2.4-beta')).toBe(true);
    expect(isPlausibleVersion('')).toBe(false);
    expect(isPlausibleVersion(null)).toBe(false);
    expect(isPlausibleVersion('12')).toBe(false); // bare integer rejected
  });

  it('rejects remote noise like download counts or unrelated numbers', () => {
    expect(isPlausibleRemoteVersion('813.02', '0.17.91')).toBe(false);
    expect(isPlausibleRemoteVersion('0.18.0', '0.17.91')).toBe(true);
    expect(isPlausibleRemoteVersion('1.0.0', '0.17.91')).toBe(true);
    expect(isPlausibleRemoteVersion('5.0.0', '0.17.91')).toBe(false);
  });
});
