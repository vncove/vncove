import { useEffect, useState } from 'react';
import { Channel } from '@tauri-apps/api/core';
import { isTauri, safeInvoke } from '../hooks/useTauri';
import type { GameCharacter } from '../types';
import './CastScanStatus.css';

export async function loadCast(gameId: string, report: (value: ScanProgress) => void) {
  if (isTauri()) {
    try {
      await safeInvoke('ensure_character_scan', { gameId, onProgress: new Channel<ScanProgress>(report) });
    } catch (error) {
      console.warn('Using cached characters after scan failure', error);
    }
  }
  return safeInvoke<GameCharacter[]>('list_game_characters', { gameId });
}

export type ScanProgress = [stage: string, completed: number, total: number];

export function ScanStatus({ progress: [stage, done, total] }: { progress: ScanProgress }) {
  const [seconds, setSeconds] = useState(0);
  useEffect(() => {
    const start = Date.now();
    const timer = window.setInterval(() => setSeconds(Math.floor((Date.now() - start) / 1000)), 1000);
    return () => window.clearInterval(timer);
  }, []);
  return (
    <div className="cast-scan-status">
      <span role="status">{stage}</span>
      <span>{total > 0 && `${done} of ${total} · `}{Math.floor(seconds / 60)}:{String(seconds % 60).padStart(2, '0')}</span>
      <progress aria-label={stage} value={total ? done : undefined} max={total || 1} />
    </div>
  );
}
