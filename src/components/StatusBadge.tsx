import type { ReadingStatus } from '../utils/statusCopy';
import { readingLabel } from '../utils/statusCopy';
import './StatusBadge.css';

interface StatusBadgeProps {
  status: ReadingStatus;
}

const colorClass: Record<ReadingStatus, string> = {
  unread: 'status-unread',
  reading: 'status-reading',
  finished: 'status-finished',
  dropped: 'status-dropped',
  on_hold: 'status-on-hold',
};

export function StatusBadge({ status }: StatusBadgeProps) {
  const s = status in colorClass ? status : ('unread' as ReadingStatus);

  return (
    <div className={`status-badge ${colorClass[s]}`}>
      <span className="status-dot" />
      {readingLabel(s)}
    </div>
  );
}
