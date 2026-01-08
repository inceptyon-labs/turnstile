import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import './StorageStatus.css';

interface StorageStatusData {
  smb_mounted: boolean;
  smb_mount_path: string;
  smb_server_url: string | null;
  http_available: boolean;
  http_endpoint: string | null;
}

export function StorageStatus() {
  const [status, setStatus] = useState<StorageStatusData | null>(null);
  const [isConnecting, setIsConnecting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const checkStatus = useCallback(async () => {
    try {
      const result = await invoke<StorageStatusData>('get_storage_status');
      setStatus(result);
      setError(null);
    } catch (e) {
      console.error('Failed to get storage status:', e);
      setError(String(e));
    }
  }, []);

  useEffect(() => {
    checkStatus();
    // Poll status every 5 seconds
    const interval = setInterval(checkStatus, 5000);
    return () => clearInterval(interval);
  }, [checkStatus]);

  const handleConnect = async () => {
    if (!status?.smb_server_url) {
      setError('SMB server URL not configured. Please set it in Settings.');
      return;
    }

    setIsConnecting(true);
    setError(null);

    try {
      await invoke('mount_smb_share');
      // Give Finder a moment to mount, then check status
      setTimeout(checkStatus, 2000);
      setTimeout(checkStatus, 5000);
    } catch (e) {
      setError(String(e));
    } finally {
      setIsConnecting(false);
    }
  };

  if (!status) {
    return (
      <div className="storage-status loading">
        <span className="storage-icon">...</span>
        <span className="storage-label">Checking...</span>
      </div>
    );
  }

  const isConnected = status.smb_mounted;
  const hasHttpFallback = status.http_available;
  const hasServerUrl = !!status.smb_server_url;
  const canConnect = hasServerUrl && !isConnected;

  return (
    <div className={`storage-status ${isConnected ? 'connected' : 'disconnected'}`}>
      <div className="storage-main" onClick={canConnect ? handleConnect : undefined}>
        <span className={`storage-icon ${isConnecting ? 'connecting' : ''}`}>
          {isConnecting ? '...' : isConnected ? '●' : '○'}
        </span>
        <span className="storage-label">
          {isConnecting
            ? 'Connecting...'
            : isConnected
              ? 'Storage Connected'
              : 'Storage Offline'}
        </span>
        {canConnect && !isConnecting && (
          <button className="storage-connect-btn" title="Connect to storage">
            Connect
          </button>
        )}
      </div>
      {!isConnected && !hasServerUrl && (
        <span className="storage-fallback" title="Configure SMB Server URL in Settings">
          Set server URL in Settings
        </span>
      )}
      {!isConnected && hasHttpFallback && (
        <span className="storage-fallback" title="HTTP fallback available">
          HTTP backup available
        </span>
      )}
      {error && <span className="storage-error">{error}</span>}
    </div>
  );
}
