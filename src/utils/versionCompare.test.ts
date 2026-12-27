import { describe, expect, it } from 'vitest';
import { compareVersionLabels, updateVersionWarning } from './versionCompare';

describe('version labels', () => {
  it('compares dotted numbers, ignoring prefixes', () => {
    expect(compareVersionLabels('v1.3', '1.2.9')).toBe(1);
    expect(compareVersionLabels('1.2', '1.2.0')).toBe(0);
    expect(compareVersionLabels('Chapter 2', 'beta')).toBeNull();
  });
  it('warns about downgrades, reinstalls and a mismatched release', () => {
    expect(updateVersionWarning('1.2', '1.3', null)).toMatch(/older/);
    expect(updateVersionWarning('1.3', '1.3', '1.4')).toMatch(/same version/);
    expect(updateVersionWarning('1.3', '1.2', '1.4')).toMatch(/available update is 1.4/);
    expect(updateVersionWarning('1.4', '1.3', '1.4')).toBeNull();
    expect(updateVersionWarning(null, '1.3', '1.4')).toBeNull();
  });
});
