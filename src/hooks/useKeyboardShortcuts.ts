import { useEffect, useCallback } from 'react';
import { useNavigate, useLocation } from 'react-router-dom';

interface ShortcutConfig {
  key: string;
  metaKey?: boolean;
  ctrlKey?: boolean;
  shiftKey?: boolean;
  altKey?: boolean;
  action: () => void;
  description: string;
}

export const SHORTCUTS: Omit<ShortcutConfig, 'action'>[] = [
  { key: '1', metaKey: true, description: 'Go to Queue' },
  { key: '2', metaKey: true, description: 'Go to Catalog' },
  { key: '3', metaKey: true, description: 'Go to Settings' },
  { key: '4', metaKey: true, description: 'Go to Logs' },
  { key: 'f', metaKey: true, description: 'Focus search' },
  { key: ',', metaKey: true, description: 'Open Settings' },
  { key: 'Escape', description: 'Close dialog / Cancel' },
];

export function useKeyboardShortcuts() {
  const navigate = useNavigate();
  const location = useLocation();

  const handleKeyDown = useCallback((event: KeyboardEvent) => {
    // Don't trigger shortcuts when typing in inputs
    const target = event.target as HTMLElement;
    const isInput = target.tagName === 'INPUT' ||
                    target.tagName === 'TEXTAREA' ||
                    target.isContentEditable;

    // Allow Escape even in inputs
    if (isInput && event.key !== 'Escape') {
      return;
    }

    const isMeta = event.metaKey || event.ctrlKey;

    // Navigation shortcuts (Cmd/Ctrl + 1-4)
    if (isMeta && !event.shiftKey && !event.altKey) {
      switch (event.key) {
        case '1':
          event.preventDefault();
          navigate('/');
          break;
        case '2':
          event.preventDefault();
          navigate('/catalog');
          break;
        case '3':
        case ',': // Cmd+, is standard for Settings on macOS
          event.preventDefault();
          navigate('/settings');
          break;
        case '4':
          event.preventDefault();
          navigate('/logs');
          break;
        case 'f':
          // Focus search if on catalog page
          event.preventDefault();
          if (location.pathname === '/catalog') {
            const searchInput = document.querySelector<HTMLInputElement>('.search-input');
            searchInput?.focus();
          } else {
            // Navigate to catalog and focus search
            navigate('/catalog');
            setTimeout(() => {
              const searchInput = document.querySelector<HTMLInputElement>('.search-input');
              searchInput?.focus();
            }, 100);
          }
          break;
      }
    }

    // Escape to close dialogs/modals
    if (event.key === 'Escape') {
      const modal = document.querySelector('.modal-overlay, .dialog-overlay');
      if (modal) {
        event.preventDefault();
        // Find and click the close/cancel button
        const closeButton = modal.querySelector<HTMLButtonElement>('.close-button, .cancel-button, [data-dismiss]');
        closeButton?.click();
      }
    }
  }, [navigate, location.pathname]);

  useEffect(() => {
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, [handleKeyDown]);
}

export function getShortcutKey(shortcut: Omit<ShortcutConfig, 'action'>): string {
  const parts: string[] = [];
  if (shortcut.metaKey) parts.push('⌘');
  if (shortcut.ctrlKey) parts.push('⌃');
  if (shortcut.altKey) parts.push('⌥');
  if (shortcut.shiftKey) parts.push('⇧');

  // Format special keys
  const keyDisplay = shortcut.key === 'Escape' ? 'Esc' :
                     shortcut.key === ',' ? ',' :
                     shortcut.key.toUpperCase();
  parts.push(keyDisplay);

  return parts.join('');
}
