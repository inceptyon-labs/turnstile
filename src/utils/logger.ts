/**
 * Simple log capture for in-app log viewing
 */

export interface LogEntry {
  timestamp: Date;
  level: 'info' | 'warn' | 'error' | 'debug';
  message: string;
  data?: unknown;
}

const MAX_LOGS = 500;
const logs: LogEntry[] = [];
const listeners: Set<() => void> = new Set();

function addLog(level: LogEntry['level'], message: string, data?: unknown) {
  const entry: LogEntry = {
    timestamp: new Date(),
    level,
    message,
    data,
  };

  logs.push(entry);

  // Keep only last MAX_LOGS entries
  if (logs.length > MAX_LOGS) {
    logs.shift();
  }

  // Notify listeners
  listeners.forEach((fn) => fn());
}

// Override console methods to capture logs
const originalConsole = {
  log: console.log.bind(console),
  info: console.info.bind(console),
  warn: console.warn.bind(console),
  error: console.error.bind(console),
  debug: console.debug.bind(console),
};

export function initLogger() {
  console.log = (...args: unknown[]) => {
    originalConsole.log(...args);
    addLog('info', args.map(String).join(' '));
  };

  console.info = (...args: unknown[]) => {
    originalConsole.info(...args);
    addLog('info', args.map(String).join(' '));
  };

  console.warn = (...args: unknown[]) => {
    originalConsole.warn(...args);
    addLog('warn', args.map(String).join(' '));
  };

  console.error = (...args: unknown[]) => {
    originalConsole.error(...args);
    addLog('error', args.map(String).join(' '));
  };

  console.debug = (...args: unknown[]) => {
    originalConsole.debug(...args);
    addLog('debug', args.map(String).join(' '));
  };

  // Capture unhandled errors
  window.addEventListener('error', (event) => {
    addLog('error', `Unhandled error: ${event.message} at ${event.filename}:${event.lineno}`);
  });

  window.addEventListener('unhandledrejection', (event) => {
    addLog('error', `Unhandled promise rejection: ${event.reason}`);
  });

  addLog('info', 'Logger initialized');
}

export function getLogs(): LogEntry[] {
  return [...logs];
}

export function clearLogs() {
  logs.length = 0;
  listeners.forEach((fn) => fn());
}

export function subscribeLogs(callback: () => void): () => void {
  listeners.add(callback);
  return () => listeners.delete(callback);
}

export function formatLogEntry(entry: LogEntry): string {
  const time = entry.timestamp.toLocaleTimeString();
  const level = entry.level.toUpperCase().padEnd(5);
  return `[${time}] ${level} ${entry.message}`;
}
