import type { WorkStatus } from '../utils/statusCopy';
import { showWorkChipOnCard, workLabel } from '../utils/statusCopy';
import './DevStatusChip.css';

interface DevStatusChipProps {
  status: WorkStatus | null | undefined;
  /** form labels are longer; chip is short. default chip */
  mode?: 'chip' | 'form';
  /** When true, hide "Story complete" (default for shelf cards). */
  hideWhenComplete?: boolean;
  className?: string;
}

export function DevStatusChip({
  status,
  mode = 'chip',
  hideWhenComplete = false,
  className = '',
}: DevStatusChipProps) {
  if (!status || status === 'unknown') return null;
  if (hideWhenComplete && !showWorkChipOnCard(status)) return null;

  const label = workLabel(status, mode);
  const tone =
    status === 'in_development'
      ? 'is-wip'
      : status === 'abandoned'
        ? 'is-abandoned'
        : 'is-complete';

  return (
    <span className={`dev-status-chip ${tone} ${className}`.trim()}>{label}</span>
  );
}
