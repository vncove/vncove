import { useEffect, useId, useState } from 'react';
import { createPortal } from 'react-dom';
import { useReportsStore } from '../stores/reportsStore';
import { formatError } from '../utils/paths';
import { showToast } from '../utils/toast';
import { ModalDialog } from './ModalDialog';
import { WhatIsSent } from './WhatIsSent';
import './Reports.css';

const HOW_LONG = 'That takes up to two weeks, and about two more until PostHog’s backups are gone too.';

/** Settings → Privacy: both switches, every message, and deletion. */
export function PrivacySettings() {
  const reports = useReportsStore((s) => s.reports);
  const { load, choose, deleteData, openProblem } = useReportsStore.getState();
  const [shown, setShown] = useState(false);
  const [asking, setAsking] = useState<'off' | 'delete' | null>(null);
  const messages = useId();

  useEffect(() => {
    void load().catch(() => {});
  }, [load]);

  // The first message leaves a moment after it is queued. Until then there is nothing to delete.
  // Crash reports alone queue nothing until something breaks.
  const beforeFirst = !!reports && reports.sends && !reports.contacted
    && (reports.usage || reports.waiting.length > 0);
  useEffect(() => {
    if (!beforeFirst) return;
    let timer: ReturnType<typeof setTimeout>;
    let stopped = false;
    const again = () => {
      timer = setTimeout(() => void load().catch(() => {}).finally(() => {
        if (!stopped) again();
      }), 2000);
    };
    again();
    return () => {
      stopped = true;
      clearTimeout(timer);
    };
  }, [beforeFirst, load]);

  const attempt = async (action: Promise<void>, done?: string) => {
    try {
      await action;
      if (done) showToast(done, 'success');
    } catch (e) {
      showToast(formatError(e), 'error');
    }
    setAsking(null);
  };

  const change = (choice: { crash?: boolean; usage?: boolean }) => {
    const next = { crash: reports?.crash ?? false, usage: reports?.usage ?? false, ...choice };
    // The install number goes with the last switch, and nothing can be deleted without it.
    if (!next.crash && !next.usage && reports?.contacted) setAsking('off');
    else void attempt(choose(next));
  };

  const all = [...(reports?.sent ?? []), ...(reports?.waiting ?? [])];

  return (
    <section className="settings-block" id="settings-privacy">
      <h2>Privacy</h2>
      <p className="settings-help">
        VNCove sends nothing about how you use it unless you turn it on here.
      </p>
      <label className="settings-check">
        <input type="checkbox" disabled={!reports} checked={reports?.crash ?? false} onChange={(e) => change({ crash: e.target.checked })} />
        <span>Send crash reports</span>
      </label>
      <p className="settings-help settings-help-tight">If something in VNCove breaks, this sends what kind of error it was and where in VNCove’s code.</p>
      <label className="settings-check">
        <input type="checkbox" disabled={!reports} checked={reports?.usage ?? false} onChange={(e) => change({ usage: e.target.checked })} />
        <span>Share anonymous usage counts</span>
      </label>
      <p className="settings-help settings-help-tight" style={{ marginBottom: 10 }}>Counts such as “a Ren’Py title opened” or “a backup failed”, never which title.</p>
      <WhatIsSent />
      {reports && !reports.sends && (reports.crash || reports.usage) && (
        <p className="settings-help settings-help-tight">This copy of VNCove isn’t an official release, so it only keeps the messages here and sends nothing.</p>
      )}
      {reports?.deletion_waiting && (
        <p className="settings-help settings-help-tight" role="status">
          VNCove will ask for your data to be deleted as soon as it can connect. {HOW_LONG}
        </p>
      )}
      <div className="reports-actions">
        <button type="button" className="btn-secondary" aria-expanded={shown} aria-controls={messages} onClick={() => {
          setShown(!shown);
          void load().catch(() => {});
        }}>
          {shown ? 'Hide what was sent' : 'Show what was sent'}
        </button>
        <button type="button" className="btn-secondary" disabled={!reports?.contacted} onClick={() => setAsking('delete')}>Delete my data</button>
        <button type="button" className="btn-secondary" onClick={() => void openProblem()}>Report a problem…</button>
      </div>
      <div id={messages} hidden={!shown}>
        {all.length === 0 ? (
          <p className="settings-help settings-help-tight">Nothing was sent, and nothing is waiting.</p>
        ) : (
          <>
            <p className="settings-help settings-help-tight">
              {`${reports?.sent.length ?? 0} sent, ${reports?.waiting.length ?? 0} waiting. These are the last messages exactly as they are sent, oldest first. Waiting ones are deleted after seven days.`}
            </p>
            {/* It scrolls, so the keyboard has to reach it. */}
            <pre className="reports-messages" tabIndex={0} role="region" aria-label="Messages">{JSON.stringify(all, null, 2)}</pre>
          </>
        )}
      </div>
      {/* The page animates with a transform, which would trap a fixed overlay inside it. */}
      {createPortal(<ModalDialog
        isOpen={asking !== null}
        title={asking === 'off' ? 'Turn reports off?' : 'Delete your data?'}
        onClose={() => setAsking(null)}
      >
        <p className="modal-subtitle">
          {asking === 'off'
            ? 'VNCove then removes your install number. What was already sent can only be deleted now, because later nothing says which messages were yours.'
            : 'This turns reports off, removes everything about them from this computer, and asks for what was sent to be deleted.'}{' '}
          {HOW_LONG}
        </p>
        <div className="reports-actions">
          {asking === 'off' && (
            <button type="button" className="btn-primary" onClick={() => void attempt(choose({ crash: false, usage: false }))}>Turn off</button>
          )}
          <button
            type="button"
            className={asking === 'off' ? 'btn-secondary' : 'btn-primary'}
            onClick={() => void attempt(deleteData(), 'Reports are off, and your data will be deleted')}
          >
            {asking === 'off' ? 'Turn off and delete what was sent' : 'Delete my data'}
          </button>
          <button type="button" className="btn-outline" onClick={() => setAsking(null)}>Cancel</button>
        </div>
      </ModalDialog>, document.body)}
    </section>
  );
}
