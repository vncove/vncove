import { useEffect, useId, useRef, type ReactNode } from 'react';
import { IconX } from './Icons';
import { FOCUSABLE } from '../utils/dialogFocus';
import './ModalDialog.css';

interface ModalDialogProps {
  isOpen: boolean;
  title: string;
  subtitle?: string;
  onClose: () => void;
  /** When true, backdrop/escape close are disabled. */
  busy?: boolean;
  /** Name of the current step. When it changes, focus moves to the new step. */
  focusKey?: string;
  children: ReactNode;
  className?: string;
}

export function ModalDialog({
  isOpen,
  title,
  subtitle,
  onClose,
  busy = false,
  focusKey,
  children,
  className = '',
}: ModalDialogProps) {
  const titleId = useId();
  const panelRef = useRef<HTMLDivElement>(null);
  const previouslyFocused = useRef<HTMLElement | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    previouslyFocused.current = document.activeElement as HTMLElement | null;
    const panel = panelRef.current;
    // A dialog can nominate where typing should start; otherwise the first control (Close) gets focus.
    const focusable =
      panel?.querySelector<HTMLElement>('[data-autofocus]:not([disabled])') ??
      panel?.querySelector<HTMLElement>(FOCUSABLE);
    focusable?.focus();

    return () => {
      previouslyFocused.current?.focus?.();
    };
  }, [isOpen]);

  const shownKey = useRef<string | undefined>(undefined);
  useEffect(() => {
    const previous = shownKey.current;
    shownKey.current = isOpen ? focusKey : undefined;
    if (!isOpen || previous === undefined || previous === focusKey) return;
    // The control that was pressed is gone, which would drop focus to the page.
    const panel = panelRef.current;
    const target = panel?.querySelector<HTMLElement>('[data-autofocus]:not([disabled])')
      ?? panel?.querySelector<HTMLElement>('.modal-subtitle')
      ?? panel?.querySelector<HTMLElement>('h2');
    if (!target) return;
    if (!target.hasAttribute('data-autofocus')) target.tabIndex = -1;
    target.focus();
  }, [isOpen, focusKey]);

  useEffect(() => {
    if (!isOpen) return;

    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape' && !busy) {
        e.preventDefault();
        onClose();
        return;
      }
      if (e.key !== 'Tab' || !panelRef.current) return;
      const nodes = panelRef.current.querySelectorAll<HTMLElement>(FOCUSABLE);
      const list = Array.from(nodes).filter((n) => !n.hasAttribute('disabled'));
      if (list.length === 0) return;
      const first = list[0];
      const last = list[list.length - 1];
      if (e.shiftKey && document.activeElement === first) {
        e.preventDefault();
        last.focus();
      } else if (!e.shiftKey && document.activeElement === last) {
        e.preventDefault();
        first.focus();
      }
    };

    document.addEventListener('keydown', onKey);
    return () => document.removeEventListener('keydown', onKey);
  }, [isOpen, busy, onClose]);

  if (!isOpen) return null;

  return (
    <div
      className="modal-overlay"
      onClick={() => {
        if (!busy) onClose();
      }}
    >
      <div
        ref={panelRef}
        className={`modal-content glass-panel ${className}`.trim()}
        role="dialog"
        aria-modal="true"
        aria-labelledby={titleId}
        onClick={(e) => e.stopPropagation()}
      >
        <button
          type="button"
          className="close-btn"
          onClick={onClose}
          disabled={busy}
          aria-label="Close"
        >
          <IconX size={16} />
        </button>
        <h2 id={titleId}>{title}</h2>
        {subtitle ? <p className="modal-subtitle">{subtitle}</p> : null}
        {children}
      </div>
    </div>
  );
}
