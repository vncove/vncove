import { useId, useState } from 'react';
import './Reports.css';

/** Says in full what reports hold. Setup and Settings show the same text. */
export function WhatIsSent() {
  const [open, setOpen] = useState(false);
  const id = useId();
  return (
    <div className="what-is-sent">
      <button type="button" className="reports-link" aria-expanded={open} aria-controls={id} onClick={() => setOpen(!open)}>
        What’s sent?
      </button>
      <div id={id} hidden={!open}>
        <p><strong>With every message:</strong> VNCove’s version, your system and its main version, the processor type, the hour, and a random install number. VNCove makes that number when you turn reports on and removes it when both are off.</p>
        <p><strong>Crash reports:</strong> the kind of error, and where in VNCove’s own code it happened.</p>
        <p><strong>Usage counts:</strong> that VNCove was opened, whether it had closed unexpectedly the time before, that a part such as Save Manager was opened, and whether imports, launches, the sandbox, backups, restores and game updates worked. Each names the engine, such as Ren’Py, and if it failed, a fixed error code.</p>
        <p><strong>Never:</strong> titles, developers, VNDB IDs, file or folder names, your name, saves, screenshots, notes, journal entries, searches, play time or anything from inside a game.</p>
        <p>Messages go to PostHog’s servers in the EU. Like any website, PostHog receives your IP address with them. VNCove’s project is set to discard it. PostHog also records when each message arrives, and keeps messages for a year.</p>
      </div>
    </div>
  );
}
