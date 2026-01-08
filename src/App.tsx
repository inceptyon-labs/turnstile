import { BrowserRouter, Routes, Route, NavLink, useLocation } from 'react-router-dom';
import Queue from './components/Queue/Queue';
import Catalog from './components/Catalog/Catalog';
import Settings from './components/Settings/Settings';
import Logs from './components/Logs/Logs';
import { ThemeToggle } from './components/ThemeToggle';
import { StorageStatus } from './components/StorageStatus/StorageStatus';
import { useKeyboardShortcuts } from './hooks/useKeyboardShortcuts';
import './styles/App.css';

function AppContent() {
  useKeyboardShortcuts();
  const location = useLocation();

  // Determine temporal mode based on current view
  const isBackwardMode = location.pathname === '/catalog';
  const temporalMode = isBackwardMode ? 'mode-backward' : 'mode-forward';

  return (
    <div className={`app stone-texture temporal-ambient ${temporalMode}`}>
      <a href="#main-content" className="skip-link">Skip to main content</a>
      <nav className="sidebar" aria-label="Main navigation">
        <div className="sidebar-header">
          <div className="sidebar-logo" title="ROTAS OPERA TENET AREPO SATOR">
            <img src="/rotas-logo.png" alt="ROTAS Pentagon" />
          </div>
          <h1>Turnstile</h1>
          <span className="subtitle">Inversion Protocol</span>
          {/* SATOR palindrome watermark */}
          <div className="sator-watermark" aria-hidden="true">
            SATOR AREPO TENET OPERA ROTAS
          </div>
        </div>
        <ul className="nav-list">
          <li>
            <NavLink to="/" className={({ isActive }) => isActive ? 'active temporal-nav-forward' : 'temporal-nav-forward'}>
              <span className="nav-temporal-icon" aria-hidden="true">▶</span>
              <span className="nav-label"><img src="/invert.png" alt="Invert" className="nav-text-img" /></span>
              <span className="nav-shortcut" aria-hidden="true">⌘1</span>
            </NavLink>
          </li>
          <li>
            <NavLink to="/catalog" className={({ isActive }) => isActive ? 'active temporal-nav-backward' : 'temporal-nav-backward'}>
              <span className="nav-temporal-icon" aria-hidden="true">◀</span>
              <span className="nav-label"><img src="/revert.png" alt="Revert" className="nav-text-img" /></span>
              <span className="nav-shortcut" aria-hidden="true">⌘2</span>
            </NavLink>
          </li>
          <li>
            <NavLink to="/settings" className={({ isActive }) => isActive ? 'active' : ''}>
              <span className="nav-label">Settings</span>
              <span className="nav-shortcut" aria-hidden="true">⌘3</span>
            </NavLink>
          </li>
          <li>
            <NavLink to="/logs" className={({ isActive }) => isActive ? 'active' : ''}>
              <span className="nav-label">Event Log</span>
              <span className="nav-shortcut" aria-hidden="true">⌘4</span>
            </NavLink>
          </li>
        </ul>
        <div className="sidebar-footer">
          <StorageStatus />
          <ThemeToggle />
        </div>
      </nav>
      <main id="main-content" className="content" tabIndex={-1}>
        <Routes>
          <Route path="/" element={<Queue />} />
          <Route path="/catalog" element={<Catalog />} />
          <Route path="/settings" element={<Settings />} />
          <Route path="/logs" element={<Logs />} />
        </Routes>
      </main>
    </div>
  );
}

function App() {
  return (
    <BrowserRouter>
      <AppContent />
    </BrowserRouter>
  );
}

export default App;
