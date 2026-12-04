import { useEffect, useCallback } from 'react';
import { useNavigate, useLocation } from 'react-router-dom';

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
