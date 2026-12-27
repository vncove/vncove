import { fireEvent, render, screen } from '@testing-library/react';
import { afterEach, expect, test, vi } from 'vitest';
import { MenuButton } from './MenuButton';

afterEach(() => vi.restoreAllMocks());

/** A page from 200 to 640, and a menu 220 wide on a button 80 wide, all drawn `zoom` times as large. */
function open(buttonLeft: number, zoom = 1) {
  vi.spyOn(HTMLElement.prototype, 'offsetWidth', 'get').mockImplementation(function (this: HTMLElement) {
    return this.getAttribute('role') === 'menu' ? 220 : 80;
  });
  vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
    const [left, width] = this.classList.contains('main-content') ? [200, 440] : [buttonLeft, 80];
    return new DOMRect(left * zoom, 0, width * zoom, 30 * zoom);
  });
  render(
    <main className="main-content">
      <MenuButton label="More" className="more" items={[{ label: 'Export progress…', onSelect: () => {} }]}>More</MenuButton>
    </main>,
  );
  fireEvent.click(screen.getByRole('button', { name: 'More' }));
  const { left } = screen.getByRole('menu').style;
  return buttonLeft + parseFloat(left);
}

test.each([1, 1.4])('a menu stays inside the page at a zoom of %s', (zoom) => {
  // Far from the sidebar it ends where its button ends.
  expect(open(500, zoom)).toBeCloseTo(360);
});

test.each([1, 1.4])('a menu does not slide under the sidebar at a zoom of %s', (zoom) => {
  expect(open(210, zoom)).toBeCloseTo(208);
});
