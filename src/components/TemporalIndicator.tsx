/**
 * TemporalIndicator - Visual compass showing operation mode
 *
 * Inspired by the turnstile mechanism in Tenet:
 * - Red = Invert/Offload - stashing files to temporal storage
 * - Blue = Revert/Restore - retrieving files from temporal storage
 */

import './TemporalIndicator.css';

interface TemporalIndicatorProps {
  direction: 'forward' | 'backward';
  label?: string;
  compact?: boolean;
}

export function TemporalIndicator({ direction, label, compact = false }: TemporalIndicatorProps) {
  if (compact) {
    return (
      <div className={`temporal-badge temporal-badge-${direction}`}>
        <span className="temporal-arrow">
          {direction === 'forward' ? '▶' : '◀'}
        </span>
        <span>{label || (direction === 'forward' ? 'INVERT' : 'REVERT')}</span>
      </div>
    );
  }

  return (
    <div className="temporal-indicator">
      <div className={`temporal-direction temporal-direction-backward ${direction === 'backward' ? 'active' : ''}`}>
        <span className="temporal-arrow">◀</span>
        <span>REVERT</span>
      </div>

      <div className={`temporal-rotor ${direction}`}>
        <span className="rotor-center"></span>
      </div>

      <div className={`temporal-direction temporal-direction-forward ${direction === 'forward' ? 'active' : ''}`}>
        <span>INVERT</span>
        <span className="temporal-arrow">▶</span>
      </div>
    </div>
  );
}
