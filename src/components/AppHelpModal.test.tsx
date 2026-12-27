import { ModalDialog } from './ModalDialog';
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { AppHelpModal } from './AppHelpModal';
import { useUiPrefsStore } from '../stores/uiPrefsStore';

// jsdom does not implement the native dialog lifecycle.
beforeEach(() => {
  HTMLDialogElement.prototype.showModal = function () { this.open = true; };
  HTMLDialogElement.prototype.close = function () { this.open = false; };
});

describe('AppHelpModal', () => {
  beforeEach(() => {
    useUiPrefsStore.setState({
      isHelpModalOpen: false,
    });
  });

  it('renders nothing when closed', () => {
    const { container } = render(<AppHelpModal />);
    expect(container).toBeEmptyDOMElement();
  });

  it('renders and supports tab switching when open', () => {
    useUiPrefsStore.setState({ isHelpModalOpen: true });
    render(<AppHelpModal />);

    expect(screen.getByText('VNCove Help')).toBeInTheDocument();
    expect(screen.getByText(/Privacy and security/)).toBeInTheDocument();

    // Switch to Shortcuts
    fireEvent.click(screen.getByText('Shortcuts'));
    expect(screen.getByText('Add title')).toBeInTheDocument();

    // Switch to Save Files
    fireEvent.click(screen.getByText('Saves'));
    expect(screen.getByText(/Finding and backing up saves/)).toBeInTheDocument();

    // Switch to Resources
    fireEvent.click(screen.getByText('Links'));
    expect(screen.getByText(/The Visual Novel Database/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'VNCove website' })).toHaveAttribute('href', 'https://vncove.github.io/vncove/');

    // Close
    fireEvent.click(screen.getByRole('button', { name: 'Close help' }));
    expect(useUiPrefsStore.getState().isHelpModalOpen).toBe(false);
  });

  it('lists a Help shortcut that every system lets through', () => {
    // macOS keeps Cmd+? for the search field of the Help menu.
    useUiPrefsStore.setState({ isHelpModalOpen: true });
    render(<AppHelpModal />);
    fireEvent.click(screen.getByText('Shortcuts'));
    expect(screen.getByText('Open Help').nextElementSibling).toHaveTextContent(/^\?$/);
  });

  it('shows save locations in Help without starting setup', () => {
    useUiPrefsStore.setState({ isHelpModalOpen: true, isSetupWizardOpen: false });
    render(<AppHelpModal />);
    fireEvent.click(screen.getByText('Saves'));
    fireEvent.click(screen.getByText('Save file locations'));
    expect(screen.getByText('Every game')).toBeVisible();
    expect(useUiPrefsStore.getState().isSetupWizardOpen).toBe(false);

    fireEvent.click(screen.getByText('Relaunch Setup Tour'));
    expect(useUiPrefsStore.getState().isSetupWizardOpen).toBe(true);
    expect(useUiPrefsStore.getState().isHelpModalOpen).toBe(false);
  });
});

it('keeps keyboard focus and Escape in Help above another dialog', () => {
  const closeUnderlying = vi.fn();
  useUiPrefsStore.setState({ isHelpModalOpen: false });
  render(<>
    <ModalDialog isOpen title="Import" onClose={closeUnderlying}>
      <button onClick={() => useUiPrefsStore.getState().openHelpModal()}>Help</button>
    </ModalDialog>
    <AppHelpModal />
  </>);
  const opener = screen.getByText('Help');
  opener.focus();
  fireEvent.click(opener);
  const first = screen.getByLabelText('Close help');
  const last = screen.getByText('Relaunch Setup Tour');
  expect(first).toHaveFocus();
  fireEvent.keyDown(first, { key: 'Tab', shiftKey: true });
  expect(last).toHaveFocus();
  fireEvent.keyDown(last, { key: 'Tab' });
  expect(first).toHaveFocus();
  fireEvent.keyDown(first, { key: 'Escape' });
  expect(closeUnderlying).not.toHaveBeenCalled();
  expect(opener).toHaveFocus();
  fireEvent.keyDown(opener, { key: 'Escape' });
  expect(closeUnderlying).toHaveBeenCalledOnce();
});

it('opens Help in the top layer above setup, the lightbox and native dialogs', () => {
  const showModal = vi.fn();
  const previous = HTMLDialogElement.prototype.showModal;
  HTMLDialogElement.prototype.showModal = showModal;
  try {
    useUiPrefsStore.setState({ isHelpModalOpen: true });
    render(<AppHelpModal />);
    expect(showModal).toHaveBeenCalledOnce();
  } finally {
    HTMLDialogElement.prototype.showModal = previous;
  }
});
