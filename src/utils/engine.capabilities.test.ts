import { describe, expect, it } from 'vitest';
import type { CoreCapabilities, CoreInfo } from '../types';
import { capsForEngine, engineLabel } from './engine';
// The catalog entry of the sample adapter in `src-tauri/tests/sample_adapter_contract.rs`.
import sampleCoreInfo from '../../src-tauri/tests/fixtures/sample_adapter_core_info.json';

// An engine the frontend doesn’t know gets the placeholder’s capabilities, until the adapter’s own
// arrive with the catalog.

const SAMPLE: CoreInfo = sampleCoreInfo;
/** `CoreCapabilities::placeholder()` in Rust: the sample's entry with its one flag cleared. */
const PLACEHOLDER: CoreCapabilities = { ...SAMPLE.capabilities, music_extractor: false };

/** Names of the flags that are set. The static table omits `character_scan` when it is off. */
const enabled = (caps: CoreCapabilities) =>
  Object.entries(caps)
    .filter(([, on]) => on)
    .map(([flag]) => flag)
    .sort();

describe('capability fallback', () => {
  it('gives an engine ID the frontend does not know the placeholder capabilities', () => {
    expect(enabled(capsForEngine('sample'))).toEqual(enabled(PLACEHOLDER));
    expect(enabled(capsForEngine('sample'))).toEqual(['progress_manual']);
    expect(enabled(capsForEngine(null))).toEqual(['progress_manual']);
    expect(enabled(capsForEngine('other'))).toEqual(['progress_manual']);
  });

  it('labels an unknown engine ID with the ID itself', () => {
    expect(engineLabel('sample')).toBe('sample');
  });

  it('takes capabilities and the label from the catalog when the adapter is in it', () => {
    const catalog: CoreInfo[] = [{ ...SAMPLE, id: 'sample' }];

    expect(capsForEngine('sample', catalog)).toEqual(SAMPLE.capabilities);
    expect(enabled(capsForEngine('sample', catalog))).toEqual(['music_extractor', 'progress_manual']);
    expect(engineLabel('sample', catalog)).toBe('Sample Engine');

    // An engine the catalog does not list still falls back.
    expect(enabled(capsForEngine('another', catalog))).toEqual(['progress_manual']);
  });
});
