import { useState, useEffect, useCallback } from 'react';
import { invoke } from '@tauri-apps/api/core';
import './Logs.css';

// Match backend EventEntry struct
interface EventEntry {
  id: number;
  timestamp: number;
  level: string;
  category: string;
  message: string;
  job_id: string | null;
  item_id: string | null;
}

interface EventsResponse {
  events: EventEntry[];
  total: number;
}

interface GetEventsRequest {
  level?: string;
  category?: string;
  limit?: number;
}

function Logs() {
  const [events, setEvents] = useState<EventEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [levelFilter, setLevelFilter] = useState<string>('');
  const [categoryFilter, setCategoryFilter] = useState<string>('');
  const [limit, setLimit] = useState(100);

  // Load events
  const loadEvents = useCallback(async () => {
    try {
      setLoading(true);
      setError(null);

      const request: GetEventsRequest = { limit };
      if (levelFilter) request.level = levelFilter;
      if (categoryFilter) request.category = categoryFilter;

      const response = await invoke<EventsResponse>('get_events', { request });
      setEvents(response.events);
    } catch (err) {
      setError(`Failed to load events: ${err}`);
      console.error('Failed to load events:', err);
    } finally {
      setLoading(false);
    }
  }, [levelFilter, categoryFilter, limit]);

  useEffect(() => {
    loadEvents();
  }, [loadEvents]);

  // Clear old events
  const handleClearOld = async () => {
    if (!confirm('Clear events older than 30 days?')) return;

    try {
      const deleted = await invoke<number>('clear_old_events', { daysOld: 30 });
      await loadEvents();
      if (deleted > 0) {
        console.log(`Cleared ${deleted} old events`);
      }
    } catch (err) {
      setError(`Failed to clear events: ${err}`);
    }
  };

  // Get level badge class
  const getLevelClass = (level: string) => {
    switch (level.toLowerCase()) {
      case 'error':
        return 'level-error';
      case 'warn':
        return 'level-warn';
      case 'info':
        return 'level-info';
      case 'debug':
        return 'level-debug';
      default:
        return '';
    }
  };

  // Format timestamp as datetime
  const formatDateTime = (timestamp: number) => {
    const date = new Date(timestamp * 1000);
    return date.toLocaleString(undefined, {
      year: 'numeric',
      month: 'short',
      day: 'numeric',
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
    });
  };

  return (
    <div className="logs-view">
      <div className="view-header">
        <h2>Entropy Record</h2>
        <p className="view-subtitle">Chronicle of temporal operations</p>
      </div>

      <div className="logs-toolbar">
        <div className="logs-filters">
          <select
            value={levelFilter}
            onChange={(e) => setLevelFilter(e.target.value)}
            className="filter-select"
          >
            <option value="">All Levels</option>
            <option value="error">Errors</option>
            <option value="warn">Warnings</option>
            <option value="info">Info</option>
            <option value="debug">Debug</option>
          </select>

          <input
            type="text"
            value={categoryFilter}
            onChange={(e) => setCategoryFilter(e.target.value)}
            placeholder="Filter by category..."
            className="filter-input"
          />

          <select
            value={limit}
            onChange={(e) => setLimit(Number(e.target.value))}
            className="filter-select"
          >
            <option value="50">50 events</option>
            <option value="100">100 events</option>
            <option value="250">250 events</option>
            <option value="500">500 events</option>
          </select>
        </div>

        <div className="logs-actions">
          <button className="btn btn-secondary btn-small" onClick={loadEvents} disabled={loading}>
            {loading ? 'Loading...' : 'Refresh'}
          </button>
          <button className="btn btn-secondary btn-small" onClick={handleClearOld}>
            Clear Old
          </button>
        </div>
      </div>

      {error && <div className="logs-error">{error}</div>}

      <div className="logs-content">
        {events.length === 0 ? (
          <div className="logs-empty">
            <p>No entropy detected</p>
            <p className="logs-empty-hint">Temporal operations will be recorded here</p>
          </div>
        ) : (
          <div className="logs-table">
            <div className="logs-header">
              <span className="col-time">Time</span>
              <span className="col-level">Level</span>
              <span className="col-category">Category</span>
              <span className="col-message">Message</span>
            </div>
            <div className="logs-list">
              {events.map((event) => (
                <div key={event.id} className={`log-row ${getLevelClass(event.level)}`}>
                  <span className="col-time">{formatDateTime(event.timestamp)}</span>
                  <span className={`col-level level-badge ${getLevelClass(event.level)}`}>
                    {event.level.toUpperCase()}
                  </span>
                  <span className="col-category">{event.category}</span>
                  <span className="col-message" title={event.message}>
                    {event.message}
                    {(event.job_id || event.item_id) && (
                      <span className="log-context">
                        {event.job_id && <span className="context-tag">Job: {event.job_id.slice(0, 8)}</span>}
                        {event.item_id && <span className="context-tag">Item: {event.item_id.slice(0, 8)}</span>}
                      </span>
                    )}
                  </span>
                </div>
              ))}
            </div>
          </div>
        )}
      </div>

      <div className="logs-footer">
        <span>{events.length} event{events.length !== 1 ? 's' : ''} shown</span>
      </div>
    </div>
  );
}

export default Logs;
