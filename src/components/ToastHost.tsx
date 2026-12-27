import { useEffect, useState } from 'react';
import { dismissToast, subscribeToasts, ToastMessage } from '../utils/toast';
import { IconCheck, IconX } from './Icons';
import './ToastHost.css';

export function ToastHost() {
  const [toasts, setToasts] = useState<ToastMessage[]>([]);

  useEffect(() => subscribeToasts(setToasts), []);

  const renderToast = (t: ToastMessage) => (
    <div key={t.id} className={`toast toast-${t.kind}`}>
      {t.kind === 'success' && <IconCheck size={16} className="toast-mark" />}
      <span className="toast-text">{t.text}</span>
      <button type="button" className="toast-dismiss" onClick={() => dismissToast(t.id)} aria-label="Dismiss">
        <IconX size={14} />
      </button>
    </div>
  );

  // Live regions stay mounted without nesting role="status"/"alert": VoiceOver ignores regions
  // mounted with their text and can repeat nested ones.
  return (
    <div className="toast-host">
      <div className="toast-live" aria-live="polite" aria-relevant="additions">
        {toasts.filter((t) => t.kind !== 'error').map(renderToast)}
      </div>
      <div className="toast-live" aria-live="assertive" aria-relevant="additions">
        {toasts.filter((t) => t.kind === 'error').map(renderToast)}
      </div>
    </div>
  );
}
