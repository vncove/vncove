import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { useUiPrefsStore } from '../stores/uiPrefsStore';
import { IconCheck } from './Icons';
import './ContextMenu.css';

export interface ContextMenuItem {
  id: string;
  label: string;
  danger?: boolean;
  checked?: boolean;
  onSelect: () => void;
}

interface ContextMenuProps {
  x: number;
  y: number;
  items: ContextMenuItem[];
  onClose: () => void;
}

export function ContextMenu({ x, y, items, onClose }: ContextMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const scale = useUiPrefsStore((s) => s.uiScale);
  const [place, setPlace] = useState({ left: x / scale, top: y / scale });

  // Keep the menu on screen. The UI scale zooms the page, so window and mouse
  // positions are divided by it to match lengths inside the page.
  useLayoutEffect(() => {
    const menu = ref.current;
    if (!menu) return;
    const fit = (at: number, size: number, room: number) =>
      Math.max(8, Math.min(at / scale, room / scale - size - 8));
    setPlace({
      left: fit(x, menu.offsetWidth, window.innerWidth),
      top: fit(y, menu.offsetHeight, window.innerHeight),
    });
  }, [x, y, items.length, scale]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        onClose();
      }
    };
    const onDown = (e: MouseEvent) => {
      if (ref.current && !ref.current.contains(e.target as Node)) {
        onClose();
      }
    };
    window.addEventListener('keydown', onKey);
    window.addEventListener('mousedown', onDown);
    return () => {
      window.removeEventListener('keydown', onKey);
      window.removeEventListener('mousedown', onDown);
    };
  }, [onClose]);

  const style: React.CSSProperties = {
    position: 'fixed',
    ...place,
    maxHeight: `${window.innerHeight / scale - 16}px`,
    overflowY: 'auto',
    zIndex: 10000,
  };

  return createPortal(
    <div ref={ref} className="ctx-menu" role="menu" style={style}>
      {items.map((item) => (
        <button
          key={item.id}
          type="button"
          role="menuitem"
          className={`ctx-item${item.danger ? ' is-danger' : ''}${item.checked ? ' is-checked' : ''}`}
          onClick={() => {
            item.onSelect();
            onClose();
          }}
        >
          {item.checked && <IconCheck size={13} className="ctx-item-check" />}
          <span>{item.label}</span>
        </button>
      ))}
    </div>,
    document.body
  );
}
