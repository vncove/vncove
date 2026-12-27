import { useEffect, useId, useState } from 'react';
import { useReportsStore } from '../stores/reportsStore';
import { openExternalUrl } from '../utils/externalUrl';
import { formatError } from '../utils/paths';
import { issueLink, problemText } from '../utils/problemReport';
import { showToast } from '../utils/toast';
import { ModalDialog } from './ModalDialog';
import './Reports.css';

async function copy(text: string) {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    showToast('VNCove couldn’t copy the report. Select the text and copy it yourself.', 'error');
    return false;
  }
}

/** A bug report the reader sees in full, edits, and posts from their own GitHub account. */
export function ReportProblemDialog() {
  const problem = useReportsStore((s) => s.problem);
  const reports = useReportsStore((s) => s.reports);
  const close = useReportsStore((s) => s.closeProblem);
  const [text, setText] = useState('');
  const [always, setAlways] = useState(false);
  const field = useId();

  useEffect(() => {
    if (!problem) return;
    setText(problemText(problem));
    setAlways(false);
    void useReportsStore.getState().load().catch(() => {});
  }, [problem]);

  if (!problem) return null;

  /** The tick counts once the reader answers, and not when they only close the window. */
  const answer = async () => {
    if (always) {
      try {
        await useReportsStore.getState().choose({ crash: true, usage: reports?.usage ?? false });
      } catch (e) {
        showToast(formatError(e), 'error');
      }
    }
    close();
  };

  const openOnGitHub = async () => {
    const { url, paste } = issueLink(text);
    if (paste && !(await copy(text))) return;
    await openExternalUrl(url);
    if (paste) showToast('The report is too long for a link, so VNCove copied it. Paste it on GitHub.', 'info');
    await answer();
  };

  return (
    <ModalDialog
      isOpen
      className="report-problem"
      title={problem.unexpected ? 'VNCove closed unexpectedly last time. Report it?' : 'Report a problem'}
      onClose={close}
    >
      <p>
        This is the whole report. Change or remove anything you like. Nothing is sent from here: GitHub opens in your
        browser, where you post it from your own account. Everyone can read it there, so leave out names, paths and
        titles you’d rather keep private.
      </p>
      <label htmlFor={field}><strong>Your report</strong></label>
      <textarea id={field} data-autofocus value={text} onChange={(e) => setText(e.target.value)} spellCheck />
      {problem.unexpected && !reports?.crash && (
        <>
          <label className="settings-check">
            <input type="checkbox" checked={always} onChange={(e) => setAlways(e.target.checked)} />
            <span>Send crash reports automatically from now on</span>
          </label>
          <p className="settings-help settings-help-tight">
            They say what kind of error it was and where in VNCove’s code, and never your games or files. You can turn
            this off in Settings, under Privacy.
          </p>
        </>
      )}
      <div className="reports-actions">
        <button type="button" className="btn-primary" onClick={() => void openOnGitHub()}>Open on GitHub</button>
        <button
          type="button"
          className="btn-secondary"
          onClick={() => void copy(text).then((done) => done && showToast('Report copied', 'success'))}
        >
          Copy report
        </button>
        <button type="button" className="btn-outline" onClick={() => void answer()}>
          {problem.unexpected ? 'Don’t report' : 'Close'}
        </button>
      </div>
    </ModalDialog>
  );
}
