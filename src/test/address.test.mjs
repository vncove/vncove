// @vitest-environment node
import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { expect, test } from 'vitest';
import { REPO, SITE_URL } from '../../scripts/build-site.mjs';
import { issueLink } from '../utils/problemReport';

// The project belongs to the vncove organization, not to a personal account.
const personal = /joshmycash(?:\/vncove|\.github\.io)/i;

test('no file points at the old personal address', () => {
  const files = execFileSync('git', ['ls-files', '-z', '--cached', '--others', '--exclude-standard'], { encoding: 'utf8' })
    .split('\0')
    .filter((path) => path && existsSync(path) && !/\.(?:png|jpe?g|webp|ico|icns|woff2)$/i.test(path));
  expect(files.filter((path) => personal.test(readFileSync(path, 'utf8')))).toEqual([]);
});

test('the website and the problem report use the organization’s repository', () => {
  expect(REPO).toBe('https://github.com/vncove/vncove');
  expect(SITE_URL).toBe('https://vncove.github.io/vncove/');
  const { url } = issueLink('What happened:');
  expect(url.startsWith(`${REPO}/issues/new?template=bug_report.yml&`)).toBe(true);
  expect(existsSync('.github/ISSUE_TEMPLATE/bug_report.yml')).toBe(true);
});
