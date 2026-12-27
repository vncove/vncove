import { describe, expect, it, vi } from 'vitest';
import * as tauriHook from '../hooks/useTauri';
import { openExternalUrl, safeExternalUrl } from './externalUrl';

describe('safeExternalUrl', () => {
  it('keeps web addresses', () => {
    expect(safeExternalUrl(' https://dev.itch.io/game ')).toBe('https://dev.itch.io/game');
    expect(safeExternalUrl('http://example.com/')).toBe('http://example.com/');
  });

  it.each([
    'javascript:alert(1)',
    'java\nscript:alert(1)',
    'file:///Applications/Calculator.app',
    'shelf://game/1',
    'data:text/html,hi',
    'dev.itch.io/game',
    '',
    null,
    undefined,
  ])('rejects %j', (url) => {
    expect(safeExternalUrl(url)).toBeNull();
  });
});

describe('openExternalUrl', () => {
  it('opens only web addresses', async () => {
    vi.spyOn(tauriHook, 'isTauri').mockReturnValue(false);
    const open = vi.spyOn(window, 'open').mockReturnValue(null);
    await openExternalUrl('javascript:alert(1)');
    expect(open).not.toHaveBeenCalled();
    await openExternalUrl('https://example.com/');
    expect(open).toHaveBeenCalledWith('https://example.com/', '_blank', 'noopener,noreferrer');
    vi.restoreAllMocks();
  });
});
