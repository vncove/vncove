import { describe, it, expect } from 'vitest';
import { render, screen } from '@testing-library/react';
import { StatusBadge } from './StatusBadge';

describe('StatusBadge component', () => {
  it('renders status reading with its dot', () => {
    const { container } = render(<StatusBadge status="reading" />);
    expect(screen.getByText('Reading')).toBeInTheDocument();
    expect(container.querySelector('.status-reading .status-dot')).toBeInTheDocument();
  });

  it('renders finished status correctly', () => {
    render(<StatusBadge status="finished" />);
    expect(screen.getByText('Finished')).toBeInTheDocument();
  });
});
