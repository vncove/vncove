import { useEffect, useLayoutEffect, useRef, useState, type CSSProperties, type KeyboardEvent, type ReactNode } from 'react';
import './MenuButton.css';

export interface MenuItem {
  label: string;
  onSelect: () => void;
  disabled?: boolean;
  /** Draw a separator above this item. */
  divider?: boolean;
}

interface MenuButtonProps {
  /** Names the menu. */
  label: string;
  items: MenuItem[];
  className: string;
  /** What the button shows. */
  children: ReactNode;
}

/** A button that opens a short menu. */
export function MenuButton({ label, items, className, children }: MenuButtonProps) {
  const [open, setOpen] = useState(false);
  const [place, setPlace] = useState<CSSProperties>();
  const buttonRef = useRef<HTMLButtonElement>(null);
  const menuRef = useRef<HTMLDivElement>(null);
  const itemRefs = useRef<Array<HTMLButtonElement | null>>([]);

  // In line with the button’s right side, but never outside the page, where the sidebar would cover it.
  useLayoutEffect(() => {
    if (!open) {
      setPlace(undefined);
      return;
    }
    const fit = () => {
      const menu = menuRef.current;
      const button = buttonRef.current;
      if (!menu || !button) return;
      const page = (menu.closest('.main-content') ?? document.documentElement).getBoundingClientRect();
      const { left, right, width } = button.getBoundingClientRect();
      // The interface size zooms the page. WebKit measures the two in different units, depending on its version.
      const zoom = width / button.offsetWidth || 1;
      const room = page.width / zoom - 16;
      const size = Math.min(menu.offsetWidth, room);
      const from = Math.max(page.left / zoom + 8, Math.min(right / zoom, page.right / zoom - 8) - size);
      setPlace({ left: from - left / zoom, right: 'auto', maxWidth: room });
    };
    fit();
    window.addEventListener('resize', fit);
    return () => window.removeEventListener('resize', fit);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    // With nothing to choose, the menu itself takes the focus, so that Escape still reaches it.
    (itemRefs.current.find((b) => b && !b.disabled) ?? menuRef.current)?.focus();
    const onDown = (e: MouseEvent) => {
      const t = e.target as Node;
      if (!menuRef.current?.contains(t) && !buttonRef.current?.contains(t)) setOpen(false);
    };
    document.addEventListener('mousedown', onDown);
    return () => document.removeEventListener('mousedown', onDown);
  }, [open]);

  const close = (refocus: boolean) => {
    setOpen(false);
    if (refocus) buttonRef.current?.focus();
  };

  const onMenuKey = (e: KeyboardEvent<HTMLDivElement>) => {
    const enabled = itemRefs.current.filter((b): b is HTMLButtonElement => Boolean(b && !b.disabled));
    const at = enabled.indexOf(document.activeElement as HTMLButtonElement);
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      close(true);
    } else if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault();
      const step = e.key === 'ArrowDown' ? 1 : -1;
      enabled[(at + step + enabled.length) % enabled.length]?.focus();
    } else if (e.key === 'Home' || e.key === 'End') {
      e.preventDefault();
      (e.key === 'Home' ? enabled[0] : enabled[enabled.length - 1])?.focus();
    } else if (e.key === 'Tab') {
      close(false);
    }
  };

  return (
    <div className="menu-wrap">
      <button
        ref={buttonRef}
        type="button"
        className={className}
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => (open ? close(true) : setOpen(true))}
        onKeyDown={(e) => {
          if (e.key === 'ArrowDown' && !open) {
            e.preventDefault();
            setOpen(true);
          }
        }}
      >
        {children}
      </button>
      {open && (
        <div ref={menuRef} className="menu-list" style={place} role="menu" aria-label={label} tabIndex={-1} onKeyDown={onMenuKey}>
          {items.map((item, i) => (
            <div key={item.label} role="none">
              {item.divider && i > 0 && <div className="menu-divider" role="separator" />}
              <button
                ref={(el) => {
                  itemRefs.current[i] = el;
                }}
                type="button"
                role="menuitem"
                className="menu-item"
                disabled={item.disabled}
                tabIndex={-1}
                onClick={() => {
                  close(true);
                  item.onSelect();
                }}
              >
                {item.label}
              </button>
            </div>
          ))}
        </div>
      )}
    </div>
  );
}
