import { render, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { DevStatusChip } from '../components/DevStatusChip';
import { WORK_OPTIONS } from '../utils/statusCopy';

it('shows no development status until something sets one', () => {
  const { container } = render(<DevStatusChip status="unknown" />);
  expect(container).toBeEmptyDOMElement();
  expect(screen.queryByText(/Story complete|In development/)).toBeNull();
  expect(WORK_OPTIONS).toContainEqual({ value: 'unknown', label: 'Not set' });
});
