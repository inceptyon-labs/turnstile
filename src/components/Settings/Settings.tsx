import { useState, useEffect, useRef, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getLogs, clearLogs, subscribeLogs, formatLogEntry, LogEntry } from '../../utils/logger';
import './Settings.css';

// T803: App version info
interface AppVersion {
  name: string;
  version: string;
  rust_version: string | null;
  target: string;
}

interface SystemInfo {
  os: string;
  arch: string;
  app_data_dir: string | null;
}

interface HealthCheck {
  healthy: boolean;
  database: { ok: boolean; message: string };
  keychain: { ok: boolean; message: string };
  disk_space: { ok: boolean; message: string };
  message: string;
}

// Saved passphrase labels stored in localStorage (Keychain doesn't support listing)
const PASSPHRASE_LABELS_KEY = 'turnstile_passphrase_labels';

// Match backend AppSettings struct
interface AppSettings {
  smb_mount_path: string;
  smb_server_url: string;
  http_endpoint: string;
  default_mode: string;
  concurrent_transfers: number;
  dest_template: string;
  encrypt_by_default: boolean;
  obfuscate_filenames: boolean;
  hash_algorithm: string;
  verify_moves_fully: boolean;
  app_mode: string;
}

function Settings() {
  const [settings, setSettings] = useState<AppSettings | null>(null);
  const [loading, setLoading] = useState(true);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [successMessage, setSuccessMessage] = useState<string | null>(null);
  const [showLogs, setShowLogs] = useState(false);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const logsEndRef = useRef<HTMLDivElement>(null);

  // T644: Passphrase management state
  const [passphraseLabels, setPassphraseLabels] = useState<string[]>([]);
  const [showAddPassphrase, setShowAddPassphrase] = useState(false);
  const [newPassphraseLabel, setNewPassphraseLabel] = useState('');
  const [newPassphraseValue, setNewPassphraseValue] = useState('');
  const [passphraseActionInProgress, setPassphraseActionInProgress] = useState<string | null>(null);

  // T803: About dialog state
  const [showAbout, setShowAbout] = useState(false);
  const [appVersion, setAppVersion] = useState<AppVersion | null>(null);
  const [systemInfo, setSystemInfo] = useState<SystemInfo | null>(null);
  const [healthCheck, setHealthCheck] = useState<HealthCheck | null>(null);
  const [loadingAbout, setLoadingAbout] = useState(false);

  // T703: App mode change state
  const [changingAppMode, setChangingAppMode] = useState(false);

  // Load passphrase labels from localStorage
  const loadPassphraseLabels = useCallback(() => {
    try {
      const stored = localStorage.getItem(PASSPHRASE_LABELS_KEY);
      if (stored) {
        setPassphraseLabels(JSON.parse(stored));
      }
    } catch {
      console.error('Failed to load passphrase labels');
    }
  }, []);

  // Save passphrase labels to localStorage
  const savePassphraseLabels = useCallback((labels: string[]) => {
    try {
      localStorage.setItem(PASSPHRASE_LABELS_KEY, JSON.stringify(labels));
      setPassphraseLabels(labels);
    } catch {
      console.error('Failed to save passphrase labels');
    }
  }, []);

  // Load settings and passphrase labels on mount
  useEffect(() => {
    loadSettings();
    loadPassphraseLabels();
  }, [loadPassphraseLabels]);

  // Subscribe to log updates
  useEffect(() => {
    setLogs(getLogs());
    const unsubscribe = subscribeLogs(() => {
      setLogs(getLogs());
    });
    return unsubscribe;
  }, []);

  // Auto-scroll logs to bottom
  useEffect(() => {
    if (showLogs && logsEndRef.current) {
      logsEndRef.current.scrollIntoView({ behavior: 'smooth' });
    }
  }, [logs, showLogs]);

  const loadSettings = async () => {
    try {
      setLoading(true);
      setError(null);
      const loaded = await invoke<AppSettings>('get_settings');
      setSettings(loaded);
    } catch (err) {
      setError(`Failed to load settings: ${err}`);
      console.error('Failed to load settings:', err);
    } finally {
      setLoading(false);
    }
  };

  const saveSettings = async () => {
    if (!settings) return;

    try {
      setSaving(true);
      setError(null);
      setSuccessMessage(null);
      await invoke('update_settings', { settings });
      setSuccessMessage('Settings saved successfully');
      setTimeout(() => setSuccessMessage(null), 3000);
    } catch (err) {
      setError(`Failed to save settings: ${err}`);
      console.error('Failed to save settings:', err);
    } finally {
      setSaving(false);
    }
  };

  const updateField = <K extends keyof AppSettings>(field: K, value: AppSettings[K]) => {
    if (!settings) return;
    setSettings({ ...settings, [field]: value });
  };

  const handleClearLogs = () => {
    clearLogs();
    setLogs([]);
  };

  // T803: Load app version and system info
  const loadAboutInfo = async () => {
    try {
      setLoadingAbout(true);
      const [version, info, health] = await Promise.all([
        invoke<AppVersion>('get_app_version'),
        invoke<SystemInfo>('get_system_info'),
        invoke<HealthCheck>('health_check'),
      ]);
      setAppVersion(version);
      setSystemInfo(info);
      setHealthCheck(health);
    } catch (err) {
      console.error('Failed to load about info:', err);
    } finally {
      setLoadingAbout(false);
    }
  };

  // T803: Open About dialog
  const handleOpenAbout = () => {
    setShowAbout(true);
    loadAboutInfo();
  };

  // T804: Export settings to file
  const handleExportSettings = async () => {
    try {
      const json = await invoke<string>('export_settings');
      // Create and download file
      const blob = new Blob([json], { type: 'application/json' });
      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = `turnstile-settings-${new Date().toISOString().split('T')[0]}.json`;
      document.body.appendChild(a);
      a.click();
      document.body.removeChild(a);
      URL.revokeObjectURL(url);
      setSuccessMessage('Settings exported successfully');
      setTimeout(() => setSuccessMessage(null), 3000);
    } catch (err) {
      setError(`Failed to export settings: ${err}`);
    }
  };

  // T804: Import settings from file
  const handleImportSettings = async () => {
    try {
      // Create file input and trigger click
      const input = document.createElement('input');
      input.type = 'file';
      input.accept = '.json';
      input.onchange = async (e) => {
        const file = (e.target as HTMLInputElement).files?.[0];
        if (!file) return;

        try {
          const json = await file.text();
          await invoke('import_settings', { json });
          await loadSettings(); // Reload settings to update UI
          setSuccessMessage('Settings imported successfully');
          setTimeout(() => setSuccessMessage(null), 3000);
        } catch (err) {
          setError(`Failed to import settings: ${err}`);
        }
      };
      input.click();
    } catch (err) {
      setError(`Failed to import settings: ${err}`);
    }
  };

  // T644: Add new passphrase to Keychain
  const handleAddPassphrase = async () => {
    if (!newPassphraseLabel.trim() || !newPassphraseValue.trim()) return;

    try {
      setPassphraseActionInProgress('add');
      await invoke('store_passphrase', {
        label: newPassphraseLabel.trim(),
        passphrase: newPassphraseValue,
      });

      // Add to tracked labels
      const updatedLabels = [...new Set([...passphraseLabels, newPassphraseLabel.trim()])];
      savePassphraseLabels(updatedLabels);

      // Clear form
      setNewPassphraseLabel('');
      setNewPassphraseValue('');
      setShowAddPassphrase(false);
      setSuccessMessage('Passphrase saved to Keychain');
      setTimeout(() => setSuccessMessage(null), 3000);
    } catch (err) {
      setError(`Failed to save passphrase: ${err}`);
    } finally {
      setPassphraseActionInProgress(null);
    }
  };

  // T644: Delete passphrase from Keychain
  const handleDeletePassphrase = async (label: string) => {
    try {
      setPassphraseActionInProgress(label);
      await invoke('delete_passphrase', { label });

      // Remove from tracked labels
      const updatedLabels = passphraseLabels.filter((l) => l !== label);
      savePassphraseLabels(updatedLabels);

      setSuccessMessage(`Passphrase "${label}" deleted from Keychain`);
      setTimeout(() => setSuccessMessage(null), 3000);
    } catch (err) {
      setError(`Failed to delete passphrase: ${err}`);
    } finally {
      setPassphraseActionInProgress(null);
    }
  };

  // T703: Handle app mode change (dock vs menu_bar)
  const handleAppModeChange = async (newMode: string) => {
    if (!settings) return;
    if (newMode === settings.app_mode) return;

    try {
      setChangingAppMode(true);
      setError(null);
      await invoke('set_app_mode', { mode: newMode });

      // Update local state
      setSettings({ ...settings, app_mode: newMode });

      const modeLabel = newMode === 'menu_bar' ? 'Menu Bar' : 'Dock';
      setSuccessMessage(`App mode changed to ${modeLabel}`);
      setTimeout(() => setSuccessMessage(null), 3000);
    } catch (err) {
      setError(`Failed to change app mode: ${err}`);
    } finally {
      setChangingAppMode(false);
    }
  };

  const getLogLevelClass = (level: LogEntry['level']): string => {
    switch (level) {
      case 'error':
        return 'log-error';
      case 'warn':
        return 'log-warn';
      case 'debug':
        return 'log-debug';
      default:
        return 'log-info';
    }
  };

  if (loading) {
    return (
      <div className="settings-view">
        <div className="view-header">
          <h2>Settings</h2>
          <p className="view-subtitle">Configure your Turnstile</p>
        </div>
        <div className="settings-loading">Loading settings...</div>
      </div>
    );
  }

  if (!settings) {
    return (
      <div className="settings-view">
        <div className="view-header">
          <h2>Settings</h2>
          <p className="view-subtitle">Configure your Turnstile</p>
        </div>
        <div className="settings-error">
          <p>Failed to load settings</p>
          <button className="btn btn-primary" onClick={loadSettings}>
            Retry
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="settings-view">
      <div className="view-header">
        <h2>Settings</h2>
        <p className="view-subtitle">Configure your Turnstile</p>
      </div>

      {error && <div className="settings-message settings-error-message">{error}</div>}
      {successMessage && <div className="settings-message settings-success-message">{successMessage}</div>}

      {/* T703: App Mode */}
      <div className="settings-section">
        <h3>Appearance</h3>
        <div className="setting-row">
          <label htmlFor="app-mode">App Mode</label>
          <div className="radio-group-horizontal">
            <label className="radio-option">
              <input
                type="radio"
                name="app-mode"
                value="dock"
                checked={settings.app_mode === 'dock'}
                onChange={() => handleAppModeChange('dock')}
                disabled={changingAppMode}
              />
              <span className="radio-content">
                <span className="radio-title">Dock</span>
                <span className="radio-desc">Show in Dock with full window</span>
              </span>
            </label>
            <label className="radio-option">
              <input
                type="radio"
                name="app-mode"
                value="menu_bar"
                checked={settings.app_mode === 'menu_bar'}
                onChange={() => handleAppModeChange('menu_bar')}
                disabled={changingAppMode}
              />
              <span className="radio-content">
                <span className="radio-title">Menu Bar</span>
                <span className="radio-desc">Hide in menu bar for quick access</span>
              </span>
            </label>
          </div>
          <p className="setting-hint">
            Menu bar mode hides the Dock icon. Click the menu bar icon to show/hide the window.
          </p>
        </div>
      </div>

      <div className="settings-section">
        <h3>Server Connection</h3>
        <div className="setting-row">
          <label htmlFor="smb-path">SMB Mount Path</label>
          <input
            id="smb-path"
            type="text"
            value={settings.smb_mount_path}
            onChange={(e) => updateField('smb_mount_path', e.target.value)}
            placeholder="/Volumes/Turnstile"
          />
          <p className="setting-hint">Local path where the SMB share will be mounted</p>
        </div>
        <div className="setting-row">
          <label htmlFor="smb-server">SMB Server URL</label>
          <input
            id="smb-server"
            type="text"
            value={settings.smb_server_url}
            onChange={(e) => updateField('smb_server_url', e.target.value)}
            placeholder="smb://unraid.local/Turnstile"
          />
          <p className="setting-hint">
            Server address for auto-connect. Leave empty to disable auto-mount.
          </p>
        </div>
        <div className="setting-row">
          <label htmlFor="http-endpoint">HTTP Endpoint (tus)</label>
          <input
            id="http-endpoint"
            type="text"
            value={settings.http_endpoint}
            onChange={(e) => updateField('http_endpoint', e.target.value)}
            placeholder="http://unraid.local:1080/files"
          />
          <p className="setting-hint">Fallback upload endpoint when SMB is unavailable</p>
        </div>
      </div>

      <div className="settings-section">
        <h3>Transfer Options</h3>
        <div className="setting-row">
          <label htmlFor="default-mode">Default Mode</label>
          <select
            id="default-mode"
            value={settings.default_mode}
            onChange={(e) => updateField('default_mode', e.target.value)}
          >
            <option value="copy">Copy (preserve local files)</option>
            <option value="move">Move (delete after verification)</option>
          </select>
        </div>
        <div className="setting-row">
          <label htmlFor="concurrent-transfers">Concurrent Transfers</label>
          <select
            id="concurrent-transfers"
            value={settings.concurrent_transfers}
            onChange={(e) => {
              const value = parseInt(e.target.value, 10);
              if (!isNaN(value) && value > 0) {
                updateField('concurrent_transfers', value);
              }
            }}
          >
            <option value="1">1</option>
            <option value="2">2</option>
            <option value="3">3</option>
            <option value="4">4</option>
          </select>
        </div>
        <div className="setting-row">
          <label htmlFor="hash-algorithm">Hash Algorithm</label>
          <select
            id="hash-algorithm"
            value={settings.hash_algorithm}
            onChange={(e) => updateField('hash_algorithm', e.target.value)}
          >
            <option value="xxhash64">xxHash64 (fastest - 10+ GB/s)</option>
            <option value="blake3">BLAKE3 (3 GB/s)</option>
            <option value="sha256">SHA-256 (300 MB/s)</option>
          </select>
          <p className="setting-hint">
            xxHash64 is recommended for speed. Source files are always hashed locally before transfer.
          </p>
        </div>
        <div className="setting-row">
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={settings.verify_moves_fully}
              onChange={(e) => updateField('verify_moves_fully', e.target.checked)}
            />
            Full verification for Move operations
          </label>
          <p className="setting-hint">
            By default, transfers use fast partial verification (head + tail + size). Enable this for
            full hash verification when moving important files. This is slower but catches all corruption.
          </p>
        </div>
      </div>

      <div className="settings-section">
        <h3>Destination Template</h3>
        <div className="setting-row">
          <label htmlFor="dest-template">Path Template</label>
          <input
            id="dest-template"
            type="text"
            value={settings.dest_template}
            onChange={(e) => updateField('dest_template', e.target.value)}
            placeholder="{root}/{device}/{yyyy}/{mm}/{source_relpath}"
          />
          <p className="setting-hint">
            Variables: {'{root}'}, {'{device}'}, {'{yyyy}'}, {'{mm}'}, {'{dd}'}, {'{source_relpath}'}
          </p>
        </div>
      </div>

      <div className="settings-section">
        <h3>Encryption</h3>
        <div className="setting-row">
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={settings.encrypt_by_default}
              onChange={(e) => updateField('encrypt_by_default', e.target.checked)}
            />
            Enable encryption by default
          </label>
        </div>
        <div className="setting-row">
          <label className="checkbox-label">
            <input
              type="checkbox"
              checked={settings.obfuscate_filenames}
              onChange={(e) => updateField('obfuscate_filenames', e.target.checked)}
            />
            Obfuscate filenames
          </label>
        </div>

        {/* T644: Saved Passphrases Management */}
        <div className="passphrase-section">
          <div className="passphrase-header">
            <span>Saved Passphrases</span>
            <button
              className="btn btn-small"
              onClick={() => setShowAddPassphrase(!showAddPassphrase)}
            >
              {showAddPassphrase ? 'Cancel' : 'Add New'}
            </button>
          </div>

          {showAddPassphrase && (
            <div className="passphrase-form">
              <div className="setting-row">
                <label htmlFor="passphrase-label">Label</label>
                <input
                  id="passphrase-label"
                  type="text"
                  value={newPassphraseLabel}
                  onChange={(e) => setNewPassphraseLabel(e.target.value)}
                  placeholder="e.g., default, work, personal"
                />
              </div>
              <div className="setting-row">
                <label htmlFor="passphrase-value">Passphrase</label>
                <input
                  id="passphrase-value"
                  type="password"
                  value={newPassphraseValue}
                  onChange={(e) => setNewPassphraseValue(e.target.value)}
                  placeholder="Minimum 12 characters"
                  autoComplete="new-password"
                />
              </div>
              <button
                className="btn btn-primary btn-small"
                onClick={handleAddPassphrase}
                disabled={
                  passphraseActionInProgress === 'add' ||
                  !newPassphraseLabel.trim() ||
                  newPassphraseValue.length < 12
                }
              >
                {passphraseActionInProgress === 'add' ? 'Saving...' : 'Save to Keychain'}
              </button>
              <p className="setting-hint">
                Passphrases are stored securely in your macOS Keychain.
              </p>
            </div>
          )}

          {passphraseLabels.length > 0 ? (
            <div className="passphrase-list">
              {passphraseLabels.map((label) => (
                <div key={label} className="passphrase-item">
                  <span className="passphrase-label">
                    <span className="passphrase-icon">🔑</span>
                    {label}
                  </span>
                  <button
                    className="btn btn-small btn-danger"
                    onClick={() => handleDeletePassphrase(label)}
                    disabled={passphraseActionInProgress === label}
                  >
                    {passphraseActionInProgress === label ? 'Deleting...' : 'Delete'}
                  </button>
                </div>
              ))}
            </div>
          ) : (
            <p className="passphrase-empty">
              No saved passphrases. Add one to enable quick encryption.
            </p>
          )}
        </div>
      </div>

      <div className="settings-actions">
        <button className="btn btn-secondary" onClick={loadSettings} disabled={saving}>
          Reset
        </button>
        <button className="btn btn-primary" onClick={saveSettings} disabled={saving}>
          {saving ? 'Saving...' : 'Save Settings'}
        </button>
      </div>

      {/* Logs Section */}
      <div className="settings-section logs-section">
        <div className="logs-header">
          <h3>Logs</h3>
          <div className="logs-actions">
            <button className="btn btn-small" onClick={() => setShowLogs(!showLogs)}>
              {showLogs ? 'Hide Logs' : 'Show Logs'}
            </button>
            {showLogs && (
              <button className="btn btn-small btn-secondary" onClick={handleClearLogs}>
                Clear
              </button>
            )}
          </div>
        </div>
        {showLogs && (
          <div className="logs-container">
            {logs.length === 0 ? (
              <div className="logs-empty">No logs yet</div>
            ) : (
              <div className="logs-list">
                {logs.map((log, index) => (
                  <div key={index} className={`log-entry ${getLogLevelClass(log.level)}`}>
                    {formatLogEntry(log)}
                  </div>
                ))}
                <div ref={logsEndRef} />
              </div>
            )}
          </div>
        )}
        <p className="setting-hint">
          For Rust backend logs, run the app from terminal: <code>bun tauri dev</code>
        </p>
      </div>

      {/* T804: Settings Export/Import */}
      <div className="settings-section">
        <h3>Backup & Restore</h3>
        <div className="export-import-actions">
          <button className="btn btn-secondary" onClick={handleExportSettings}>
            Export Settings
          </button>
          <button className="btn btn-secondary" onClick={handleImportSettings}>
            Import Settings
          </button>
        </div>
        <p className="setting-hint">
          Export your settings to a JSON file for backup or transfer to another device.
        </p>
      </div>

      {/* T803: About Section */}
      <div className="settings-section about-section">
        <h3>About</h3>
        <button className="btn btn-secondary" onClick={handleOpenAbout}>
          About Turnstile
        </button>
      </div>

      {/* T803: About Dialog */}
      {showAbout && (
        <div className="dialog-overlay" onClick={() => setShowAbout(false)}>
          <div className="dialog about-dialog" onClick={(e) => e.stopPropagation()}>
            <div className="about-header">
              <h2>Turnstile</h2>
              <span className="about-tagline">The Inversion Protocol</span>
            </div>

            {loadingAbout ? (
              <div className="about-loading">Loading...</div>
            ) : (
              <div className="about-content">
                {appVersion && (
                  <div className="about-info-group">
                    <div className="about-info-row">
                      <span className="about-label">Version</span>
                      <span className="about-value">{appVersion.version}</span>
                    </div>
                    <div className="about-info-row">
                      <span className="about-label">Platform</span>
                      <span className="about-value">{appVersion.target}</span>
                    </div>
                    {appVersion.rust_version && (
                      <div className="about-info-row">
                        <span className="about-label">Rust Version</span>
                        <span className="about-value">{appVersion.rust_version}</span>
                      </div>
                    )}
                  </div>
                )}

                {systemInfo && (
                  <div className="about-info-group">
                    <div className="about-info-row">
                      <span className="about-label">OS</span>
                      <span className="about-value">{systemInfo.os}</span>
                    </div>
                    <div className="about-info-row">
                      <span className="about-label">Architecture</span>
                      <span className="about-value">{systemInfo.arch}</span>
                    </div>
                    {systemInfo.app_data_dir && (
                      <div className="about-info-row">
                        <span className="about-label">Data Directory</span>
                        <span className="about-value about-path">{systemInfo.app_data_dir}</span>
                      </div>
                    )}
                  </div>
                )}

                {healthCheck && (
                  <div className="about-health">
                    <div className="about-health-header">
                      <span>System Status</span>
                      <span className={`health-badge ${healthCheck.healthy ? 'healthy' : 'unhealthy'}`}>
                        {healthCheck.healthy ? 'Healthy' : 'Issues Detected'}
                      </span>
                    </div>
                    <div className="health-checks">
                      <div className={`health-item ${healthCheck.database.ok ? 'ok' : 'error'}`}>
                        <span className="health-indicator">{healthCheck.database.ok ? '✓' : '✗'}</span>
                        <span>Database</span>
                      </div>
                      <div className={`health-item ${healthCheck.keychain.ok ? 'ok' : 'error'}`}>
                        <span className="health-indicator">{healthCheck.keychain.ok ? '✓' : '✗'}</span>
                        <span>Keychain</span>
                      </div>
                      <div className={`health-item ${healthCheck.disk_space.ok ? 'ok' : 'error'}`}>
                        <span className="health-indicator">{healthCheck.disk_space.ok ? '✓' : '✗'}</span>
                        <span>Disk</span>
                      </div>
                    </div>
                  </div>
                )}

                <div className="about-footer">
                  <p>Built with Tauri, React, and Rust</p>
                  <p className="about-copyright">
                    A file offloading solution for Unraid storage
                  </p>
                </div>
              </div>
            )}

            <div className="dialog-actions">
              <button className="btn btn-primary" onClick={() => setShowAbout(false)}>
                Close
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

export default Settings;
