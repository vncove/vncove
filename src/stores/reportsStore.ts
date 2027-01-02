import { create } from 'zustand';
import { safeInvoke } from '../hooks/useTauri';
import type { Problem, Reports } from '../types';

interface ReportsState {
  /** `null` until it is loaded. */
  reports: Reports | null;
  /** Open while the reader writes a bug report. */
  problem: Problem | null;
  load: () => Promise<void>;
  choose: (choice: { crash: boolean; usage: boolean }) => Promise<void>;
  deleteData: () => Promise<void>;
  openProblem: () => Promise<void>;
  /** Opens the report if VNCove closed unexpectedly and the reader wasn't asked yet. */
  askAboutClose: () => Promise<void>;
  closeProblem: () => void;
}

const NO_PROBLEM: Problem = {
  computer: { app_version: '', system: '', system_version: '', processor: '' },
  unexpected: false,
  crashed_version: null,
  crashes: [],
};

/** Goes up when a choice or deletion begins and when it ends. */
let changes = 0;

async function change(command: string, args?: Record<string, unknown>): Promise<Reports> {
  changes += 1;
  try {
    return await safeInvoke<Reports>(command, args);
  } finally {
    changes += 1;
  }
}

export const useReportsStore = create<ReportsState>((set, get) => ({
  reports: null,
  problem: null,
  load: async () => {
    const before = changes;
    const reports = await safeInvoke<Reports | null>('get_reports');
    // An answer from before a choice would show the old switches, and the next click would save them.
    if (before === changes) set({ reports });
  },
  choose: async (choice) => set({ reports: await change('choose_reports', choice) }),
  deleteData: async () => set({ reports: await change('delete_report_data') }),
  openProblem: async () => {
    // Someone who wants to report a problem can do so even if VNCove can't add anything itself.
    const problem = await safeInvoke<Problem | null>('get_problem').catch(() => null);
    set({ problem: problem ?? NO_PROBLEM });
  },
  askAboutClose: async () => {
    const problem = await safeInvoke<Problem | null>('get_problem').catch(() => null);
    if (problem?.unexpected && !get().problem) set({ problem });
  },
  closeProblem: () => {
    if (get().problem?.unexpected) void safeInvoke('answer_unexpected_close').catch(() => {});
    set({ problem: null });
  },
}));
