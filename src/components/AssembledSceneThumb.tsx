import { useEffect, useRef, useState } from 'react';
import { toAssetUrl } from '../utils/paths';

interface AssembledSceneThumbProps {
  layout?: import('../types').SpriteLayout;
  maxEdge?: number;
  layers: string[];
  alt?: string;
  className?: string;
  /** Portraits require the complete stack and frame the upper part of tall sprites. */
  portrait?: boolean;
  requireAll?: boolean;
  /** Layer path to frame closely (for example a face plate), when `portrait` is set. */
  focus?: string;
  onReady?: (size: { width: number; height: number }) => void;
  onFailure?: () => void;
  /** How to place differently sized plates on the bake canvas. */
  align?: 'top' | 'center' | 'bottom';
}

function loadImage(url: string): Promise<HTMLImageElement | null> {
  return new Promise((resolve) => {
    const img = new Image();
    img.decoding = 'async';
    img.onload = () => resolve(img);
    img.onerror = () => resolve(null);
    img.src = url;
  });
}

/**
 * Bake layered art into one canvas bitmap for Art Shelf tiles.
 * Loads plates in parallel; draws when the tile scrolls into view.
 */
export function AssembledSceneThumb({
  layers,
  layout,
  maxEdge = 720,
  alt = '',
  className,
  align = 'top',
  portrait = false,
  requireAll = false,
  focus,
  onReady,
  onFailure,
}: AssembledSceneThumbProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const [ready, setReady] = useState(false);
  const [failed, setFailed] = useState(false);
  const [shouldDraw, setShouldDraw] = useState(false);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    if (typeof IntersectionObserver === 'undefined') {
      setShouldDraw(true);
      return;
    }
    const obs = new IntersectionObserver(
      (entries) => {
        if (entries.some((e) => e.isIntersecting)) {
          setShouldDraw(true);
          obs.disconnect();
        }
      },
      { rootMargin: '200px' }
    );
    obs.observe(el);
    return () => obs.disconnect();
  }, []);

  const layoutKey = JSON.stringify(layout);
  const layersKey = layers.join('|');
  useEffect(() => {
    if (failed) onFailure?.();
  }, [failed, onFailure]);

  useEffect(() => {
    if (!shouldDraw || !layersKey) return;
    const layers = layersKey.split('|');
    const placement: typeof layout = layoutKey ? JSON.parse(layoutKey) : undefined;
    setFailed(false);
    setReady(false);
    let cancelled = false;
    const urls = layers.map((p) => toAssetUrl(p)).filter((u): u is string => Boolean(u));
    if (!urls.length) {
      setFailed(true);
      return;
    }

    (async () => {
      const loaded = (await Promise.all(urls.map(loadImage))).filter(
        (img): img is HTMLImageElement => Boolean(img)
      );
      if (cancelled) return;
      if (!loaded.length || ((portrait || placement || requireAll) && loaded.length !== layers.length) ||
          (placement && placement.offsets.length !== layers.length)) {
        setFailed(true);
        return;
      }

      const w = placement?.size?.[0] ?? Math.max(...loaded.map((img, i) => (img.naturalWidth || img.width) + (placement?.offsets[i][0] ?? 0)));
      const h = placement?.size?.[1] ?? Math.max(...loaded.map((img, i) => (img.naturalHeight || img.height) + (placement?.offsets[i][1] ?? 0)));
      const canvas = canvasRef.current;
      if (!canvas || w <= 0 || h <= 0) {
        setFailed(true);
        return;
      }

      const scale = Math.min(1, maxEdge / Math.max(w, h));
      const cw = Math.max(1, Math.round(w * scale));
      const ch = Math.max(1, Math.round(h * scale));
      canvas.width = cw;
      canvas.height = ch;
      const ctx = canvas.getContext('2d');
      if (!ctx) {
        setFailed(true);
        return;
      }

      ctx.clearRect(0, 0, cw, ch);
      const focusIndex = portrait && focus ? layers.indexOf(focus) : -1;
      const focusCanvas = focusIndex >= 0 ? document.createElement('canvas') : null;
      const focusCtx = focusCanvas?.getContext('2d') ?? null;
      if (focusCanvas) {
        focusCanvas.width = cw;
        focusCanvas.height = ch;
      }
      if (placement?.mirror) {
        focusCtx?.translate(cw, 0);
        focusCtx?.scale(-1, 1);
        ctx.translate(cw, 0);
        ctx.scale(-1, 1);
      }
      for (const [index, img] of loaded.entries()) {
        const iw = img.naturalWidth || img.width;
        const ih = img.naturalHeight || img.height;
        if (iw <= 0 || ih <= 0) continue;
        const dw = Math.max(1, Math.round(iw * scale));
        const dh = Math.max(1, Math.round(ih * scale));
        if (placement) {
          const [x, y] = placement.offsets[index];
          ctx.drawImage(img, Math.round(x * scale), Math.round(y * scale), dw, dh);
          if (index === focusIndex) focusCtx?.drawImage(img, Math.round(x * scale), Math.round(y * scale), dw, dh);
          continue;
        }
        const dx = Math.round((cw - dw) / 2);
        const dy =
          align === 'bottom'
            ? ch - dh
            : align === 'center'
              ? Math.round((ch - dh) / 2)
              : 0;
        ctx.drawImage(img, dx, dy, dw, dh);
        if (index === focusIndex) focusCtx?.drawImage(img, dx, dy, dw, dh);
      }
      if (portrait) {
        // Read only a small alpha mask. A cross-origin asset may be drawable but
        // unreadable; in that case keep the uncropped stack.
        const bounds = (source: HTMLCanvasElement) => {
          const mask = document.createElement('canvas');
          mask.width = mask.height = 96;
          const probe = mask.getContext('2d');
          if (!probe) return null;
          probe.drawImage(source, 0, 0, 96, 96);
          const pixels = probe.getImageData(0, 0, 96, 96).data;
          let left = 96, right = 0, top = 96, bottom = 0;
          for (let i = 0; i < 96 * 96; i++) {
            if (pixels[i * 4 + 3] < 24) continue;
            const x = i % 96, y = Math.floor(i / 96);
            left = Math.min(left, x);
            right = Math.max(right, x + 1);
            top = Math.min(top, y);
            bottom = Math.max(bottom, y + 1);
          }
          if (right <= left || bottom <= top) return null;
          return { left: left * cw / 96, right: right * cw / 96, top: top * ch / 96, bottom: bottom * ch / 96 };
        };
        try {
          const whole = bounds(canvas);
          const face = focusCanvas ? bounds(focusCanvas) : null;
          // Ignore specks such as a lone blush plate; they make a useless frame.
          const useFace = face && whole &&
            (face.right - face.left) * (face.bottom - face.top) > 0.004 * (whole.right - whole.left) * (whole.bottom - whole.top);
          let zoom = 0, centerX = 0, top = 0;
          if (useFace && face) {
            // Head-and-shoulders: the face plate sits a little above the middle.
            const fw = face.right - face.left, fh = face.bottom - face.top;
            zoom = 300 / Math.max(fw * 2, fh * 1.6);
            centerX = (face.left + face.right) / 2;
            top = (face.top + face.bottom) / 2 - 190 / zoom;
          } else if (whole) {
            const width = whole.right - whole.left, height = whole.bottom - whole.top;
            zoom = 380 / Math.min(height, Math.max(width * 1.12, height * 0.58));
            centerX = (whole.left + whole.right) / 2;
            top = whole.top - 10 / zoom;
          }
          const crop = zoom ? document.createElement('canvas') : null;
          const target = crop?.getContext('2d');
          if (crop && target) {
            crop.width = 300;
            crop.height = 400;
            target.drawImage(canvas, 150 - centerX * zoom, -top * zoom, cw * zoom, ch * zoom);
            canvas.width = 300;
            canvas.height = 400;
            ctx.drawImage(crop, 0, 0);
          }
        } catch { /* Keep the original canvas when pixel access is restricted. */ }
      }
      setReady(true);
      onReady?.({ width: canvas.width, height: canvas.height });
    })();

    return () => {
      cancelled = true;
    };
  }, [shouldDraw, layersKey, align, portrait, focus, layoutKey, maxEdge, requireAll, onReady]);

  return (
    <div ref={wrapRef} role={alt ? 'img' : undefined} aria-label={alt || undefined} className={className} aria-hidden={alt ? undefined : true}>
      {!failed && <canvas ref={canvasRef} className="arts-img arts-assembled-canvas" />}
      {!ready && !failed && <div className="arts-assembled-pending" />}
      {failed && <div className="arts-assembled-pending is-failed" aria-label={alt || 'Scene'} />}
    </div>
  );
}
