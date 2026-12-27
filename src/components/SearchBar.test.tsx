import { fireEvent, render, screen } from '@testing-library/react';
import { expect, it } from 'vitest';
import { SearchBar } from './SearchBar';

// With these on, macOS takes the first Escape for itself and the page never sees it.
it('keeps macOS text suggestions off the search box', () => {
  render(<SearchBar resultCount={0} popularTags={[]} />);
  const search = screen.getByRole('searchbox');
  expect(search).toHaveAttribute('autocorrect', 'off');
  expect(search).toHaveAttribute('autocomplete', 'off');
  expect(search).toHaveAttribute('spellcheck', 'false');
});

it('lets Escape leave the search box without throwing away the search', () => {
  render(<SearchBar resultCount={0} popularTags={[]} />);
  const search = screen.getByRole('searchbox');
  search.focus();
  fireEvent.change(search, { target: { value: 'echo' } });

  // False means the default, which clears a search box in WebKit, was prevented.
  expect(fireEvent.keyDown(search, { key: 'Escape' })).toBe(false);
  expect(search).not.toHaveFocus();
  expect(search).toHaveValue('echo');
});
