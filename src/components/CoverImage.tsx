import { useState, useRef, useEffect } from 'react';
import { IconBook } from './Icons';
import './CoverImage.css';

interface CoverImageProps {
  src: string;
  alt?: string;
  className?: string;
  loading?: 'lazy' | 'eager';
  decoding?: 'async' | 'auto' | 'sync';
}

/**
 * Visual novel card frame:
 * Standard Japanese visual novel box art (3:4 aspect ratio, ~0.75).
 * - Native portrait art (0.60 - 0.82) fills edge-to-edge seamlessly (`object-fit: cover`).
 * - Wide/landscape/square art (w/h > 0.82 or < 0.60) is contained (`object-fit: contain`)
 *   with an ambient Gaussian-blurred backdrop of the artwork and soft shadow depth.
 */
export function CoverImage({
  src,
  alt = '',
  className,
  loading = 'lazy',
  decoding = 'async',
}: CoverImageProps) {
  const [fit, setFit] = useState<'cover' | 'contain'>('cover');
  const [hasError, setHasError] = useState(false);
  const imgRef = useRef<HTMLImageElement>(null);

  const evaluateFit = (img: HTMLImageElement) => {
    const w = img.naturalWidth;
    const h = img.naturalHeight;
    if (!w || !h) return;
    const ratio = w / h;
    // Target box standard is 3:4 (0.75).
    // Images between 0.60 (tall portrait/Steam capsule) and 0.82 (B5 box/VNDB)
    // crop minimally and look best in full-bleed cover mode.
    // Wider images (0.83+ e.g. square 1:1, 4:3, 16:9 widescreen) or narrow spines (<0.60)
    // switch to contain with ambient blur to prevent ugly cropping.
    setFit(ratio >= 0.60 && ratio <= 0.82 ? 'cover' : 'contain');
  };

  useEffect(() => {
    setHasError(false);
    if (imgRef.current && imgRef.current.complete && imgRef.current.naturalWidth > 0) {
      evaluateFit(imgRef.current);
    }
  }, [src]);

  if (hasError) {
    return (
      <div className={`cover-frame cover-frame-fallback ${className || ''}`.trim()} aria-hidden>
        <div className="cover-fallback-glyph">
          <IconBook size={28} strokeWidth={1.5} />
        </div>
      </div>
    );
  }

  return (
    <div className={`cover-frame ${className || ''}`.trim()} data-fit={fit}>
      {fit === 'contain' && (
        <div className="cover-blur-wrap" aria-hidden>
          <img
            src={src}
            alt=""
            className="cover-blur-bg"
            loading="lazy"
            decoding="async"
            onError={() => setHasError(true)}
          />
          <div className="cover-blur-overlay" />
        </div>
      )}
      <img
        ref={imgRef}
        src={src}
        alt={alt}
        className="cover-main"
        data-fit={fit}
        loading={loading}
        decoding={decoding}
        onError={() => setHasError(true)}
        onLoad={(e) => {
          evaluateFit(e.currentTarget);
        }}
      />
    </div>
  );
}
