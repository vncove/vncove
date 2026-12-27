import packageJson from '../../package.json';
import type { Problem } from '../types';

export const REPOSITORY = packageJson.repository.url.replace(/\.git$/, '');
/** The project's website, which GitHub Pages serves from the repository. */
export const WEBSITE = REPOSITORY.replace(/^https:\/\/github\.com\/([^/]+)\//, 'https://$1.github.io/') + '/';

/** GitHub refuses longer addresses. */
const LONGEST_ADDRESS = 7000;

const SYSTEMS: Record<string, string> = { macos: 'macOS', windows: 'Windows', linux: 'Linux' };

/** The report the reader starts from. It holds nothing they can't see in the text. */
export function problemText({ computer, unexpected, crashed_version, crashes }: Problem): string {
  const system = [SYSTEMS[computer.system], computer.system_version, computer.processor]
    .filter((part) => part && part !== 'other')
    .join(' ');
  const about = [
    `VNCove ${computer.app_version || packageJson.version}`,
    system,
    crashed_version && `It closed while it was version ${crashed_version}.`,
  ];
  const errors = crashes.flatMap(({ fault, place, trace }) => [
    `${fault} at ${place}`,
    ...trace.filter((line) => line !== place).map((line) => `  ${line}`),
  ]);
  return [
    'What happened:',
    unexpected ? 'VNCove closed unexpectedly.\n' : '\n',
    'What I did just before:',
    '\n',
    'About this copy of VNCove:',
    ...about.filter(Boolean),
    ...(errors.length > 0 ? ['', 'Errors it noted:', ...errors] : []),
  ].join('\n');
}

export interface IssueLink {
  url: string;
  /** The report is too long for an address and has to be pasted. */
  paste: boolean;
}

/** GitHub's bug form with the report filled in. Nothing is posted until the reader does it there. */
export function issueLink(text: string): IssueLink {
  const link = (description: string) => {
    const fields = new URLSearchParams({ template: 'bug_report.yml', version: packageJson.version, description });
    return `${REPOSITORY}/issues/new?${fields}`;
  };
  const url = link(text);
  if (url.length <= LONGEST_ADDRESS) return { url, paste: false };
  return { url: link('Paste the report here. VNCove copied it.'), paste: true };
}
