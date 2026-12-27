import { Component, type ReactNode } from 'react';
import { useReportsStore } from '../stores/reportsStore';
import { noteInterfaceError } from '../utils/interfaceErrors';
import { ReportProblemDialog } from './ReportProblemDialog';
import './ErrorBoundary.css';

/** Shown instead of an empty window when the interface breaks. */
export class ErrorBoundary extends Component<{ children: ReactNode }, { failed: boolean }> {
  state = { failed: false };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown) {
    noteInterfaceError(error);
  }

  render() {
    if (!this.state.failed) return this.props.children;
    return (
      <main className="error-boundary">
        <h1>VNCove hit a problem</h1>
        <p role="alert">Your library and saves aren’t affected. Reload to go on.</p>
        <div className="error-boundary-actions">
          <button type="button" className="btn-primary" onClick={() => window.location.reload()}>Reload</button>
          <button type="button" className="btn-outline" onClick={() => void useReportsStore.getState().openProblem()}>
            Report a problem…
          </button>
        </div>
        <ReportProblemDialog />
      </main>
    );
  }
}
