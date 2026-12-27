import { beforeEach, describe, expect, it, vi } from 'vitest';
import { render, screen } from '@testing-library/react';
import * as tauriHook from '../hooks/useTauri';
import { MOCK_GAMES } from '../data/mockData';
import { ProtectionChip, ProtectionPanel, useProtection } from './ProtectionPanel';

function Shown() {
  const protection = useProtection(MOCK_GAMES[0]);
  return (
    <>
      <ProtectionChip protection={protection} />
      <ProtectionPanel protection={protection} />
    </>
  );
}

describe('ProtectionPanel', () => {
  const invoke = vi.spyOn(tauriHook, 'safeInvoke');
  beforeEach(() => invoke.mockReset());

  it('lists what the system enforces', async () => {
    invoke.mockResolvedValue({
      level: 'contained',
      summary: 'The sandbox is on.',
      details: [{ topic: 'Network', enforced: true, text: 'Blocked.' }],
    });
    render(<Shown />);
    expect(await screen.findByText('Sandboxed')).toBeInTheDocument();
    expect(screen.getByText('Blocked.')).toBeInTheDocument();
  });

  it('says before a launch why a title will not open', async () => {
    invoke.mockResolvedValue({ level: 'blocked', summary: 'VNCove can’t sandbox Wine.', details: [] });
    render(<Shown />);
    expect(await screen.findByText('Can’t open sandboxed')).toBeInTheDocument();
    expect(screen.getByText('VNCove can’t sandbox Wine.')).toBeInTheDocument();
  });

  it('shows a gap with its own label, colour and icon, not the same as no sandbox', async () => {
    const gap = {
      level: 'partial',
      summary: 'The sandbox is on, with a gap. A game can ask macOS to open a web page.',
      details: [{ topic: 'Other programs', enforced: false, text: 'It can ask macOS to open a web page.' }],
    };
    invoke.mockResolvedValue(gap);
    const { container, unmount } = render(<Shown />);
    expect(await screen.findByText('Sandboxed, with a gap')).toBeInTheDocument();
    expect(screen.getByText(gap.summary)).toBeInTheDocument();
    expect(container.querySelector('.detail-chip-warn')).not.toBeNull();
    expect(container.querySelector('.detail-chip-danger')).toBeNull();
    expect(container.querySelector('.protection-panel.is-partial')).not.toBeNull();
    const gapIcon = container.querySelector('.protection-summary svg')?.innerHTML ?? '';
    expect(gapIcon).not.toEqual('');
    unmount();

    invoke.mockResolvedValue({ level: 'off', summary: 'The sandbox is off.', details: [] });
    const off = render(<Shown />);
    expect(await screen.findByText('Not sandboxed')).toBeInTheDocument();
    expect(off.container.querySelector('.detail-chip-danger')).not.toBeNull();
    expect(off.container.querySelector('.detail-chip-warn')).toBeNull();
    const offIcon = off.container.querySelector('.protection-summary svg')?.innerHTML ?? '';
    expect(gapIcon).not.toEqual(offIcon);
  });

  it('claims nothing when the check fails or has no answer', async () => {
    invoke.mockRejectedValue('database is locked');
    const { unmount } = render(<Shown />);
    expect(await screen.findByText(/couldn’t check the sandbox/)).toBeInTheDocument();
    expect(screen.queryByText('Sandboxed')).toBeNull();
    unmount();
    invoke.mockResolvedValue(null);
    render(<Shown />);
    await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
    expect(screen.queryByText('Sandboxed')).toBeNull();
  });
});
