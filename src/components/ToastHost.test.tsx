import { afterEach, expect, it } from 'vitest';
import { act, render, screen } from '@testing-library/react';
import { ToastHost } from './ToastHost';
import { dismissToast, showToast, subscribeToasts } from '../utils/toast';

afterEach(() => {
  let ids: number[] = [];
  subscribeToasts((all) => (ids = all.map((t) => t.id)))();
  act(() => ids.forEach(dismissToast));
});

it('announces success politely, with a check mark that only sighted readers get', () => {
  const { container } = render(<ToastHost />);
  act(() => showToast('Settings saved', 'success', { stays: true }));
  act(() => showToast('Couldn’t save', 'error', { stays: true }));
  const [polite, assertive] = [...container.querySelectorAll('[aria-live]')];
  expect(polite).toHaveAttribute('aria-live', 'polite');
  expect(polite).toHaveTextContent(/^Settings saved$/);
  expect(polite.querySelector('.toast-mark')).toHaveAttribute('aria-hidden', 'true');
  expect(assertive).toHaveAttribute('aria-live', 'assertive');
  expect(assertive.querySelector('.toast-mark')).toBeNull();
  expect(screen.getAllByRole('button', { name: 'Dismiss' })).toHaveLength(2);
});
