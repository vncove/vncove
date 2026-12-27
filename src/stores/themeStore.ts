import { create } from 'zustand';
import { persist } from 'zustand/middleware';

export type ThemeId = 'artisan' | 'midnight' | 'sakura';

export interface ThemeColors {
  wall: string;
  shelf: string;
  paper: string;
  ink: string;
  accent: string;
}

export const THEME_META: {
  id: ThemeId;
  name: string;
  blurb: string;
  colors: ThemeColors;
}[] = [
  {
    id: 'artisan',
    name: 'Folio',
    blurb: 'Ivory paper, charcoal ink, and coral accents.',
    colors: {
      wall: '#ece9e3',
      shelf: '#25252d',
      paper: '#fffdf8',
      ink: '#252329',
      accent: '#ad303f',
    },
  },
  {
    id: 'midnight',
    name: 'Afterglow',
    blurb: 'Soft charcoal and warm coral for night reading.',
    colors: {
      wall: '#16161b',
      shelf: '#18181f',
      paper: '#2d2c33',
      ink: '#f9f3e9',
      accent: '#ff9581',
    },
  },
  {
    id: 'sakura',
    name: 'Sakura',
    blurb: 'Blush paper with deep burgundy accents.',
    colors: {
      wall: '#f1e5e5',
      shelf: '#392331',
      paper: '#fffaf5',
      ink: '#321f2a',
      accent: '#8e304f',
    },
  },
];

interface ThemeState {
  activeThemeId: ThemeId;
  setTheme: (id: ThemeId) => void;
}

export function applyTheme(id: ThemeId) {
  if (typeof document === 'undefined') return;
  document.documentElement.dataset.theme = id;
  const match = THEME_META.find((t) => t.id === id);
  if (match) {
    const meta = document.querySelector('meta[name="theme-color"]');
    if (meta) {
      meta.setAttribute('content', match.colors.wall);
    }
  }
}

export const useThemeStore = create<ThemeState>()(
  persist(
    (set) => ({
      activeThemeId: 'artisan',
      setTheme: (id) => {
        applyTheme(id);
        set({ activeThemeId: id });
      },
    }),
    {
      name: 'vncove-theme',
      onRehydrateStorage: () => (state) => {
        if (state?.activeThemeId) applyTheme(state.activeThemeId);
      },
    }
  )
);
