import { useEffect, useState } from 'react';
import { safeInvoke } from '../hooks/useTauri';
import { Game, Protection, ProtectionLevel } from '../types';
import { formatError } from '../utils/paths';
import { IconAlertTriangle, IconPackage, IconShield } from './Icons';
import './ProtectionPanel.css';

const LABELS: Record<ProtectionLevel, string> = {
  contained: 'Sandboxed',
  partial: 'Sandboxed, with a gap',
  off: 'Not sandboxed',
  blocked: 'Can’t open sandboxed',
};

/**
 * What VNCove enforces for this title on this system. `null` until it is known.
 * Asked again when `installs` changes, because an update can put other files in the same folder,
 * and when the title opens or closes.
 */
export function useProtection(game: Game | null, installs = 0, isOpen = false): Protection | null {
  const [protection, setProtection] = useState<Protection | null>(null);
  const { id, sandboxed, block_network, path, engine, pinned_runtime } = game ?? {};
  useEffect(() => {
    setProtection(null);
    if (!id) return;
    let current = true;
    safeInvoke<Protection>('get_launch_protection', { gameId: id })
      .then((p) => current && setProtection(p?.level ? p : null))
      .catch((e) => {
        // An unanswered question must not look like protection.
        if (current) {
          setProtection({ level: 'blocked', summary: `VNCove couldn’t check the sandbox. ${formatError(e)}`, details: [] });
        }
      });
    return () => {
      current = false;
    };
  }, [id, sandboxed, block_network, path, engine, pinned_runtime, installs, isOpen]);
  return protection;
}

export function ProtectionChip({ protection }: { protection: Protection | null }) {
  if (!protection) return null;
  // "Sandboxed, with a gap" (partial) must not read as alarming as "Not sandboxed" (off/blocked):
  // contained is the accent, partial is a caution amber, off and blocked are the danger colour.
  const chip =
    protection.level === 'contained'
      ? 'detail-chip-sandbox'
      : protection.level === 'partial'
        ? 'detail-chip-warn'
        : 'detail-chip-danger';
  return (
    <span className={`detail-chip ${chip}`} title={protection.summary}>
      {LABELS[protection.level]}
    </span>
  );
}

export function ProtectionPanel({ protection }: { protection: Protection | null }) {
  if (!protection) return null;
  const Icon =
    protection.level === 'contained'
      ? IconPackage
      : protection.level === 'partial'
        ? IconShield
        : IconAlertTriangle;
  return (
    <div className={`protection-panel is-${protection.level}`} role="group" aria-label="What this title can reach">
      <p className="protection-summary">
        <Icon size={16} aria-hidden />
        <span>{protection.summary}</span>
      </p>
      {protection.details.length > 0 && (
        <dl>
          {protection.details.map((detail) => (
            <div key={detail.topic} className={detail.enforced ? '' : 'is-open'}>
              <dt>{detail.topic}</dt>
              <dd>{detail.text}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  );
}
