import { AssembledSceneThumb } from './AssembledSceneThumb';
import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { GalleryImage } from '../types';
import { toAssetUrl } from '../utils/paths';
import { safeInvoke } from '../hooks/useTauri';
import { showToast } from '../utils/toast';
import {
  IconX,
  IconChevronLeft,
  IconChevronRight,
  IconStar,
  IconCopy,
  IconFolder,
  IconEdit,
  IconCheck,
  IconExternalLink,
  IconImage,
} from './Icons';
import './Lightbox.css';

interface LightboxProps {
  images: GalleryImage[];
  initialIndex: number;
  gameId?: string;
  onClose: () => void;
  onToggleFavorite?: (img: GalleryImage) => void;
  onImageUpdated?: (updated: GalleryImage) => void;
  onSelectCharacterFilter?: (charName: string) => void;
  /** True when the image is a spoiler the reader hasn't chosen to see yet. */
  isConcealed?: (img: GalleryImage) => boolean;
  onReveal?: (img: GalleryImage) => void;
  /** True when the image's character must not be named (not met yet). */
  hideCharacter?: (img: GalleryImage) => boolean;
}

const CATEGORY_LABEL: Record<string, string> = {
  cg: 'CG',
  bg: 'Background',
  sprite: 'Sprite',
  event: 'Event',
  ui: 'UI',
  other: 'Other',
};

/** Where the pointer is over the image, as a transform-origin, measured on the unscaled box. */
function pointerOrigin(e: React.MouseEvent<HTMLDivElement>): string {
  const el = e.currentTarget;
  const stage = el.parentElement?.getBoundingClientRect();
  if (!stage || el.offsetWidth === 0 || el.offsetHeight === 0) return '50% 50%';
  // The viewport is centred in the stage and scales in place, so its resting box is known.
  const left = stage.left + (stage.width - el.offsetWidth) / 2;
  const top = stage.top + (stage.height - el.offsetHeight) / 2;
  const pct = (v: number) => Math.max(0, Math.min(100, v * 100));
  return `${pct((e.clientX - left) / el.offsetWidth)}% ${pct((e.clientY - top) / el.offsetHeight)}%`;
}

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

export function Lightbox({
  images,
  initialIndex,
  gameId,
  onClose,
  onToggleFavorite,
  onImageUpdated,
  onSelectCharacterFilter,
  isConcealed,
  onReveal,
  hideCharacter,
}: LightboxProps) {
  // Follow the image, not its position: favoriting can re-sort or shrink the list underneath.
  const [currentPath, setCurrentPath] = useState(() => images[initialIndex]?.path);
  const [lastIndex, setLastIndex] = useState(initialIndex);
  const foundIndex = images.findIndex((img) => img.path === currentPath);
  const currentIndex = foundIndex >= 0 ? foundIndex : Math.max(0, Math.min(lastIndex, images.length - 1));
  const modalRef = useRef<HTMLDivElement | null>(null);
  /** Saves an unsaved notes draft; kept in a ref so navigation and close can call the latest one. */
  const flushNotesRef = useRef<() => void>(() => {});
  const [zoomOrigin, setZoomOrigin] = useState('50% 50%');
  const [showInspector, setShowInspector] = useState(false);
  const [zoomLevel, setZoomLevel] = useState<1 | 2>(1);
  const [userNotes, setUserNotes] = useState('');
  const [savingNotes, setSavingNotes] = useState(false);
  const [notesSaved, setNotesSaved] = useState(false);
  const [detectedDims, setDetectedDims] = useState<{ width: number; height: number } | null>(null);
  const imgRef = useRef<HTMLImageElement | null>(null);

  const currentImage = images[currentIndex];
  const shownPath = currentImage?.path;

  useEffect(() => {
    if (foundIndex >= 0) setLastIndex(foundIndex);
    else if (shownPath) setCurrentPath(shownPath);
  }, [foundIndex, shownPath]);

  // Reset per image only: a favorite toggle re-creates the object and must not wipe a notes draft.
  useEffect(() => {
    if (!currentImage) return;
    setUserNotes(currentImage.user_notes || '');
    setNotesSaved(false);
    setZoomLevel(1);
    setDetectedDims(
      currentImage.width && currentImage.height
        ? { width: currentImage.width, height: currentImage.height }
        : null
    );
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [shownPath]);

  const step = useCallback(
    (by: number) => {
      if (images.length === 0) return;
      const next = (currentIndex + by + images.length) % images.length;
      flushNotesRef.current();
      setCurrentPath(images[next].path);
      setLastIndex(next);
    },
    [images, currentIndex]
  );
  const handleNext = useCallback(() => step(1), [step]);
  const handlePrev = useCallback(() => step(-1), [step]);

  // Keyboard focus moves into the viewer, stays there, and goes back where it came from.
  useEffect(() => {
    const previous = document.activeElement as HTMLElement | null;
    modalRef.current?.querySelector<HTMLElement>('.btn-lightbox-close')?.focus();
    return () => previous?.focus?.();
  }, []);

  const handleToggleFav = useCallback(async () => {
    if (!currentImage) return;
    const newFav = !currentImage.is_favorite;
    if (onToggleFavorite) {
      onToggleFavorite(currentImage);
    }
    if (currentImage.id) {
      try {
        await safeInvoke('toggle_art_favorite', { artId: currentImage.id, favorite: newFav });
        if (onImageUpdated) {
          onImageUpdated({ ...currentImage, is_favorite: newFav });
        }
      } catch (e) {
        showToast('Couldn’t update the favorite. Try again.', 'error');
      }
    }
  }, [currentImage, onToggleFavorite, onImageUpdated]);

  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Tab' && modalRef.current) {
        const nodes = Array.from(modalRef.current.querySelectorAll<HTMLElement>(FOCUSABLE));
        const first = nodes[0];
        const last = nodes[nodes.length - 1];
        const inside = modalRef.current.contains(document.activeElement);
        if (!inside || (e.shiftKey && document.activeElement === first)) {
          e.preventDefault();
          (e.shiftKey ? last : first)?.focus();
        } else if (!e.shiftKey && document.activeElement === last) {
          e.preventDefault();
          first?.focus();
        }
        return;
      }
      if (e.key === 'Escape') {
        e.preventDefault();
        flushNotesRef.current();
        onClose();
        return;
      }
      if ((e.target as HTMLElement)?.tagName === 'TEXTAREA' || (e.target as HTMLElement)?.tagName === 'INPUT') {
        return;
      }
      if (e.metaKey || e.ctrlKey || e.altKey) return;
      if (e.key === 'ArrowRight' || e.key === 'l') {
        handleNext();
      } else if (e.key === 'ArrowLeft' || e.key === 'h') {
        handlePrev();
      } else if (e.key === 'f' || e.key === 'F') {
        void handleToggleFav();
      } else if (e.key === 'i' || e.key === 'I') {
        setShowInspector((prev) => !prev);
      }
    };

    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleNext, handlePrev, handleToggleFav, onClose]);

  if (images.length === 0 || !currentImage) return null;

  const isComposite = currentImage.path.startsWith('composite:');
  const compositeLayers = isComposite
    ? currentImage.path
        .slice('composite:'.length)
        .split('|')
        .map((p) => toAssetUrl(p.trim()))
        .filter((u): u is string => Boolean(u))
    : [];
  const url = isComposite ? null : toAssetUrl(currentImage.path);
  const concealed = Boolean(isConcealed?.(currentImage));
  const characterName =
    !concealed && currentImage.character_name && !hideCharacter?.(currentImage) ? currentImage.character_name : null;
  const displayName = concealed
    ? 'Hidden image'
    : isComposite
      ? currentImage.name.replace(/\.png$/i, '')
      : currentImage.name;
  const savedNotes = (currentImage.user_notes || '').trim();
  const notesDirty = userNotes.trim() !== savedNotes;

  const handleSaveNotes = async () => {
    if (!currentImage.id) return;
    // Captured now: by the time the save returns, the viewer may be on another image.
    const target = currentImage;
    const cleaned = userNotes.trim() || null;
    setSavingNotes(true);
    try {
      await safeInvoke('update_art_notes', { artId: target.id, notes: cleaned });
      setNotesSaved(true);
      onImageUpdated?.({ ...target, user_notes: cleaned });
      showToast('Notes saved', 'success');
    } catch (e) {
      showToast('Couldn’t save your notes. Try again.', 'error');
    } finally {
      setSavingNotes(false);
    }
  };

  // Like the character dossier: leaving an image never drops what was typed.
  flushNotesRef.current = () => {
    if (notesDirty && currentImage.id && !savingNotes) void handleSaveNotes();
  };
  const close = () => {
    flushNotesRef.current();
    onClose();
  };

  const handleSetAsCover = async () => {
    if (!gameId || !currentImage.id) {
      showToast('This image can’t be used as a cover. Re-extract the art and try again.', 'info');
      return;
    }
    try {
      await safeInvoke('set_art_as_game_cover', { gameId, artId: currentImage.id });
      showToast('Cover updated', 'success');
    } catch (e) {
      showToast('Couldn’t set the cover. Try again.', 'error');
    }
  };

  const handleRevealInFinder = async () => {
    try {
      await safeInvoke('reveal_art_in_file_manager', { filePath: currentImage.path });
    } catch (e) {
      showToast('Couldn’t show the file.', 'error');
    }
  };

  const handleCopyPath = async () => {
    try {
      const text =
        currentImage.path.startsWith('composite:')
          ? currentImage.folder || currentImage.path
          : currentImage.path;
      await navigator.clipboard.writeText(text);
      showToast(
        currentImage.path.startsWith('composite:') ? 'Folder path copied' : 'File path copied',
        'success'
      );
    } catch {
      showToast('Couldn’t copy the file path.', 'error');
    }
  };

  const formatFileSize = (bytes?: number | null) => {
    if (!bytes) return null;
    if (bytes >= 1024 * 1024) {
      return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    }
    return `${Math.round(bytes / 1024)} KB`;
  };

  // The page behind animates with a transform, which would trap a fixed overlay inside it
  // (the viewer ended up under the sidebar); portal to <body> so it covers the window.
  return createPortal(
    <div className="lightbox-overlay" onClick={close} role="dialog" aria-modal="true" aria-label="Image viewer">
      <div
        ref={modalRef}
        className={`lightbox-modal ${showInspector ? 'has-inspector' : ''}`}
        onClick={(e) => e.stopPropagation()}
      >
        {/* Top Control Bar */}
        <header className="lightbox-hud-top">
          <div className="lightbox-hud-meta">
            <span className="lightbox-index-badge">
              {currentIndex + 1} / {images.length}
            </span>
            <span className="lightbox-name-display" title={concealed ? undefined : currentImage.path}>
              {displayName}
            </span>
            {isComposite && (
              <span className="lightbox-cat-badge cat-assembled">Assembled</span>
            )}
            {currentImage.category && (
              <span className={`lightbox-cat-badge cat-${currentImage.category}`}>
                {CATEGORY_LABEL[currentImage.category] ?? currentImage.category}
              </span>
            )}
            {detectedDims && (
              <span className="lightbox-res-pill">
                {detectedDims.width} × {detectedDims.height}
              </span>
            )}
            {formatFileSize(currentImage.file_size_bytes) && (
              <span className="lightbox-size-pill">
                {formatFileSize(currentImage.file_size_bytes)}
              </span>
            )}
          </div>

          <div className="lightbox-hud-actions">
            {!isComposite && (
              <button
                type="button"
                className={`btn-lightbox-tool ${currentImage.is_favorite ? 'is-favorited' : ''}`}
                aria-pressed={Boolean(currentImage.is_favorite)}
                aria-label={currentImage.is_favorite ? 'Favorited' : 'Favorite'}
                title={currentImage.is_favorite ? 'Remove from favorites (F)' : 'Add to favorites (F)'}
                onClick={() => void handleToggleFav()}
              >
                <IconStar size={16} filled={Boolean(currentImage.is_favorite)} />
                <span className="tool-label">{currentImage.is_favorite ? 'Favorited' : 'Favorite'}</span>
              </button>
            )}

            <button
              type="button"
              className={`btn-lightbox-tool ${showInspector ? 'is-active' : ''}`}
              aria-expanded={showInspector}
              aria-label="Details & notes"
              title="Show details and your notes (I)"
              onClick={() => setShowInspector((prev) => !prev)}
            >
              <IconEdit size={15} />
              <span className="tool-label">Details &amp; notes</span>
            </button>

            <button
              type="button"
              className="btn-lightbox-close"
              onClick={close}
              aria-label="Close image viewer"
              title="Close (Esc)"
            >
              <IconX size={18} />
            </button>
          </div>
        </header>

        {/* Center Stage & Image View */}
        <div className="lightbox-stage">
          {images.length > 1 && (
            <button
              type="button"
              className="lightbox-nav lightbox-prev"
              onClick={handlePrev}
              aria-label="Previous image"
              title="Previous (←)"
            >
              <IconChevronLeft size={24} />
            </button>
          )}

          <div
            className={`lightbox-viewport ${zoomLevel === 2 ? 'is-zoomed' : ''}${concealed ? ' is-concealed' : ''}`}
            style={zoomLevel === 2 ? { transformOrigin: zoomOrigin } : undefined}
            onClick={
              concealed
                ? undefined
                : (e) => {
                    setZoomOrigin(pointerOrigin(e));
                    setZoomLevel((z) => (z === 1 ? 2 : 1));
                  }
            }
            // Zoomed in, the picture follows the pointer so every corner can be reached.
            onMouseMove={zoomLevel === 2 ? (e) => setZoomOrigin(pointerOrigin(e)) : undefined}
            title={concealed ? undefined : zoomLevel === 2 ? 'Move to look around · click to zoom out' : 'Click to zoom in'}
          >
            {concealed && (
              <div className="lightbox-spoiler-curtain">
                <strong>Spoiler</strong>
                <span>This image is hidden by your spoiler setting.</span>
                <button type="button" className="btn-lightbox-tool" onClick={() => onReveal?.(currentImage)}>
                  Show image
                </button>
              </div>
            )}
            {currentImage.spriteLayout && !concealed ? (
              <AssembledSceneThumb
                layers={currentImage.path.replace(/^composite:/, '').split('|')}
                layout={currentImage.spriteLayout}
                maxEdge={4096}
                className="lightbox-composite lightbox-native"
                alt={displayName}
              />
            ) : isComposite && !concealed ? (
              <div className="lightbox-composite" role="img" aria-label={displayName}>
                {compositeLayers.map((layerUrl, i) => (
                  <img
                    key={`${layerUrl}-${i}`}
                    ref={i === 0 ? imgRef : undefined}
                    src={layerUrl}
                    alt=""
                    className={i === 0 ? 'lightbox-composite-base' : 'lightbox-composite-layer'}
                    onLoad={
                      i === 0
                        ? (e) => {
                            const target = e.currentTarget;
                            if (!detectedDims) {
                              setDetectedDims({
                                width: target.naturalWidth,
                                height: target.naturalHeight,
                              });
                            }
                          }
                        : undefined
                    }
                    onError={(e) => {
                      e.currentTarget.style.display = 'none';
                    }}
                  />
                ))}
              </div>
            ) : (
              <img
                ref={imgRef}
                src={url || undefined}
                alt={displayName}
                className="lightbox-image"
                onLoad={(e) => {
                  const target = e.currentTarget;
                  if (!detectedDims) {
                    setDetectedDims({ width: target.naturalWidth, height: target.naturalHeight });
                  }
                }}
              />
            )}
          </div>

          {images.length > 1 && (
            <button
              type="button"
              className="lightbox-nav lightbox-next"
              onClick={handleNext}
              aria-label="Next image"
              title="Next (→)"
            >
              <IconChevronRight size={24} />
            </button>
          )}
        </div>

        {/* Collapsible Dossier & Metadata Inspector Drawer */}
        {showInspector && (
          <aside className="lightbox-inspector-drawer" aria-label="Details and notes">
            <div className="inspector-head">
              <h3>Details</h3>
              <button
                type="button"
                className="btn-icon-subtle"
                onClick={() => setShowInspector(false)}
                aria-label="Close details"
                title="Close details"
              >
                <IconX size={14} />
              </button>
            </div>

            <div className="inspector-body">
              {/* Character Cast Association */}
              <div className="inspector-section">
                <span className="inspector-label">Character</span>
                {characterName ? (
                  <div className="inspector-char-card">
                    <span className="inspector-char-name">{characterName}</span>
                    {onSelectCharacterFilter && (
                      <button
                        type="button"
                        className="btn-char-filter-jump"
                        onClick={() => {
                          onSelectCharacterFilter(characterName);
                          close();
                        }}
                      >
                        <IconExternalLink size={12} /> Show all their art
                      </button>
                    )}
                  </div>
                ) : (
                  <p className="inspector-subtle-hint">
                    No character linked to this image.
                  </p>
                )}
              </div>

              {/* Technical Specifications */}
              <div className="inspector-section">
                <span className="inspector-label">File</span>
                <dl className="inspector-specs-list">
                  <div className="spec-row">
                    <dt>Dimensions</dt>
                    <dd>{detectedDims ? `${detectedDims.width} × ${detectedDims.height}` : 'Unknown'}</dd>
                  </div>
                  {currentImage.file_size_bytes && (
                    <div className="spec-row">
                      <dt>File size</dt>
                      <dd>{formatFileSize(currentImage.file_size_bytes)}</dd>
                    </div>
                  )}
                  <div className="spec-row">
                    <dt>Folder</dt>
                    <dd className="spec-folder">{concealed ? 'Hidden' : currentImage.folder || 'Root'}</dd>
                  </div>
                  <div className="spec-row">
                    <dt>Source</dt>
                    <dd>{currentImage.source === 'vndb' ? 'VNDB' : 'Game files'}</dd>
                  </div>
                </dl>
              </div>

              {!isComposite && (
                <div className="inspector-section">
                  <div className="inspector-section-head">
                    <label className="inspector-label" htmlFor="lightbox-notes">
                      Your notes
                    </label>
                    {notesSaved && (
                      <span className="notes-saved-pill" role="status">
                        <IconCheck size={11} /> Saved
                      </span>
                    )}
                  </div>
                  <textarea
                    id="lightbox-notes"
                    className="inspector-notes-textarea"
                    rows={4}
                    placeholder="Where this is from, a favorite line, what it meant…"
                    value={userNotes}
                    onChange={(e) => {
                      setUserNotes(e.target.value);
                      setNotesSaved(false);
                    }}
                  />
                  <button
                    type="button"
                    className="btn-primary btn-save-notes"
                    disabled={savingNotes || !currentImage.id || !notesDirty}
                    onClick={() => void handleSaveNotes()}
                  >
                    {savingNotes ? 'Saving…' : 'Save notes'}
                  </button>
                </div>
              )}

              {isComposite ? (
                <div className="inspector-section">
                  <span className="inspector-label">Layers</span>
                  <p className="inspector-subtle-hint">
                    {compositeLayers.length} stacked plates from this scene pack (default variants).
                  </p>
                  <div className="inspector-action-buttons">
                    <button
                      type="button"
                      className="btn-outline btn-full-width"
                      onClick={() => void handleCopyPath()}
                    >
                      <IconCopy size={14} /> Copy folder path
                    </button>
                  </div>
                </div>
              ) : (
                <div className="inspector-section">
                  <span className="inspector-label">Actions</span>
                  <div className="inspector-action-buttons">
                    {gameId && (
                      <button
                        type="button"
                        className="btn-outline btn-full-width"
                        onClick={() => void handleSetAsCover()}
                        title="Use this image as the game’s cover in your library"
                      >
                        <IconImage size={14} /> Set as cover
                      </button>
                    )}
                    <button
                      type="button"
                      className="btn-outline btn-full-width"
                      onClick={() => void handleRevealInFinder()}
                    >
                      <IconFolder size={14} /> Show in folder
                    </button>
                    <button
                      type="button"
                      className="btn-outline btn-full-width"
                      onClick={() => void handleCopyPath()}
                    >
                      <IconCopy size={14} /> Copy file path
                    </button>
                  </div>
                </div>
              )}
            </div>
          </aside>
        )}
      </div>
    </div>,
    document.body
  );
}
