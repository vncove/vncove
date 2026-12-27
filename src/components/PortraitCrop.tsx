import { useRef, useState } from 'react';
import type { SpriteLayout } from '../types';
import { AssembledSceneThumb } from './AssembledSceneThumb';

// Offsets are fractions of the frame, so the same crop works at any display size.
export interface PortraitFrame {
  zoom: number;
  x: number;
  y: number;
}

interface Source {
  src: string;
  name: string;
  layout?: SpriteLayout;
}

const fit: PortraitFrame = { zoom: 1, x: 0, y: 0 };
type Size = { width: number; height: number };

function frameBounds(size: Size, zoom: number) {
  const ratio = (size.width / size.height) / (3 / 4);
  // Keep at least part of the source inside the frame, including narrow sprites.
  return {
    x: Math.min(1, ratio) * zoom / 2,
    y: Math.min(1, 1 / ratio) * zoom / 2,
  };
}

export function FramedPortrait({ src, name, layout, frame, onReady, onFailure }: Source & {
  frame: PortraitFrame;
  onReady?: (size: Size) => void;
  onFailure: () => void;
}) {
  return (
    <div className="framed-portrait">
      <div className="portrait-window">
        <div className="portrait-transform" style={{
          transform: `translate(${frame.x * 100}%, ${frame.y * 100}%) scale(${frame.zoom})`,
        }}>
          <AssembledSceneThumb
            layers={src.replace(/^composite:/, '').split('|').map(p => p.trim())}
            layout={layout}
            className="portrait-source"
            alt={name}
            requireAll
            maxEdge={1440}
            onReady={onReady}
            onFailure={onFailure}
          />
        </div>
      </div>
    </div>
  );
}

export function PortraitCrop({ src, name, layout, initial, onSave, onCancel }: Source & {
  initial?: PortraitFrame;
  onSave: (frame?: PortraitFrame) => void;
  onCancel: () => void;
}) {
  const [frame, setFrame] = useState(initial ?? fit);
  const [size, setSize] = useState<Size | null>(null);
  const [failed, setFailed] = useState(false);
  const drag = useRef<{ id: number; x: number; y: number; start: PortraitFrame } | null>(null);
  const bounds = frameBounds(size ?? { width: 3, height: 4 }, frame.zoom);
  const zoomTo = (zoom: number) => {
    // Scale the translation too so the source point under the center stays put.
    const factor = zoom / frame.zoom;
    update({ zoom, x: frame.x * factor, y: frame.y * factor });
  };
  const update = (next: PortraitFrame) => {
    if (!size) return;
    const max = frameBounds(size, next.zoom);
    setFrame({
      zoom: next.zoom,
      x: Math.max(-max.x, Math.min(max.x, next.x)),
      y: Math.max(-max.y, Math.min(max.y, next.y)),
    });
  };
  return (
    <div className="portrait-crop">
      {failed ? <p role="alert">Couldn’t load this portrait. Choose another image.</p> : (
        <div className="crop-workspace">
          <div className="crop-stage"
            onPointerDown={e => {
              if (!size || e.button !== 0 || drag.current) return;
              e.currentTarget.setPointerCapture(e.pointerId);
              drag.current = { id: e.pointerId, x: e.clientX, y: e.clientY, start: frame };
            }}
            onPointerMove={e => {
              const d = drag.current;
              if (!d || d.id !== e.pointerId) return;
              const box = e.currentTarget.getBoundingClientRect();
              update({ ...d.start, x: d.start.x + (e.clientX - d.x) / box.width,
                y: d.start.y + (e.clientY - d.y) / box.height });
            }}
            onLostPointerCapture={e => { if (drag.current?.id === e.pointerId) drag.current = null; }}
          >
            <FramedPortrait src={src} name={name} layout={layout} frame={frame}
              onReady={setSize} onFailure={() => setFailed(true)} />
          </div>
          <div className="crop-controls">
            <p>Drag the image to position it.</p>
            <label>Zoom <span>{Math.round(frame.zoom * 100)}%</span>
              <input type="range" aria-label="Zoom" min="1" max="6" step="0.05" value={frame.zoom}
                disabled={!size} onChange={e => zoomTo(Number(e.target.value))} />
            </label>
            {(['x', 'y'] as const).map(axis => (
              <label key={axis}>{axis === 'x' ? 'Horizontal position' : 'Vertical position'}
                <input type="range" min={-Math.floor(bounds[axis] * 1000) / 1000} max={Math.floor(bounds[axis] * 1000) / 1000} step="0.001"
                  disabled={!size} value={frame[axis]}
                  onChange={e => update({ ...frame, [axis]: Number(e.target.value) })} />
              </label>
            ))}
            <button type="button" className="btn-outline" onClick={() => setFrame(fit)}>Fit whole image</button>
          </div>
        </div>
      )}
      <div className="portrait-footer">
        {initial && <button type="button" className="btn-ghost crop-reset" onClick={() => onSave()}>Remove crop</button>}
        <button type="button" className="btn-ghost" onClick={onCancel}>Cancel</button>
        <button type="button" className="btn-primary" disabled={!size || failed} onClick={() => onSave(frame)}>Save crop</button>
      </div>
    </div>
  );
}
