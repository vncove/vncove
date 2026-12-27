import { describe, expect, it } from 'vitest';
import { describeError, featureOf } from './interfaceErrors';

const error = (stack: string, name = 'Error') => Object.assign(new Error('Secret Garden'), { name, stack });

describe('describeError', () => {
  it('reads the places of WebKit and Chromium', () => {
    const webkit = 'open@tauri://localhost/assets/index-a_B-1.js:12:345\n@tauri://localhost/assets/index-a_B-1.js:1:2';
    expect(describeError(error(webkit))!.places).toEqual(['assets/index-a_B-1.js:12:345', 'assets/index-a_B-1.js:1:2']);
    const chromium = 'Error: Secret Garden\n    at open (http://tauri.localhost/assets/index-a.js:12:345)\n    at http://tauri.localhost/assets/index-a.js:1:2';
    expect(describeError(error(chromium))!.places).toEqual(['assets/index-a.js:12:345', 'assets/index-a.js:1:2']);
  });

  it('leaves out names, messages and other files', () => {
    const stack = 'SecretGarden@tauri://localhost/assets/index-a.js:1:2\nx@file:///Users/ana/Secret.js:1:1\nassets/Ana diary.js:1:1';
    const noted = describeError(error(stack, 'Secret Garden'))!;
    expect(noted).toEqual({ fault: 'Error', places: ['assets/index-a.js:1:2'] });
  });

  it('never reads a place from the message, which some stacks repeat', () => {
    const told = 'assets/index-Private.js:1:2';
    const frame = '    at open (http://tauri.localhost/assets/index-a.js:12:345)';
    const places = (message: string, stack: string) => describeError(Object.assign(new Error(message), { stack }))!.places;
    for (const message of [told, `Can’t read\n${told}`, `Can’t read\n    at ${told}\n    at x (${told})`]) {
      expect(places(message, `Error: ${message}\n${frame}`)).toEqual(['assets/index-a.js:12:345']);
    }
    // The message was changed after the stack was made.
    expect(places('Other', `TypeError: ${told}\n${frame}`)).toEqual(['assets/index-a.js:12:345']);
    expect(places(told, `Error: ${told}`)).toEqual([]);
    // WebKit’s stack begins with the innermost place, also if the message looks like a part of it.
    for (const message of ['', 'open', 'index', told]) {
      expect(places(message, 'open@tauri://localhost/assets/index-a.js:1:2\n@tauri://localhost/assets/index-a.js:3:4'))
        .toEqual(['assets/index-a.js:1:2', 'assets/index-a.js:3:4']);
    }
  });

  it('ignores anything that is not an error', () => {
    for (const reason of ['Couldn’t open /Users/ana', null, undefined, { message: 'x' }]) {
      expect(describeError(reason)).toBeNull();
    }
    expect(describeError(new DOMException('x', 'AbortError'))!.fault).toBe('DOMException');
  });

  it('stops after eight places', () => {
    expect(describeError(error('@tauri://localhost/assets/a.js:1:1\n'.repeat(50)))!.places).toHaveLength(8);
  });
});

it('names a page without the title it belongs to', () => {
  expect(featureOf('/game/secret-garden/saves')).toBe('save_manager');
  expect(featureOf('/game/x/art')).toBe('art_shelf');
  expect(featureOf('/game/x/music')).toBe('music_shelf');
  expect(featureOf('/game/x/translate')).toBe('translate');
  expect(featureOf('/journal')).toBe('journal');
  expect(featureOf('/game/secret-garden')).toBeNull();
  expect(featureOf('/')).toBeNull();
});
