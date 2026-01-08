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

/**
 * TemporalProgress - Progress bar that fills in the appropriate direction
 */
interface TemporalProgressProps {
  percent: number;
  direction: 'forward' | 'backward';
  showShimmer?: boolean;
}

export function TemporalProgress({ percent, direction, showShimmer = true }: TemporalProgressProps) {
  const fillClass = direction === 'forward' ? 'progress-fill-forward' : 'progress-fill-backward';

  return (
    <div className="progress-temporal">
      <div
        className={`${fillClass} ${showShimmer ? '' : 'no-shimmer'}`}
        style={{ width: `${Math.min(100, Math.max(0, percent))}%` }}
      />
    </div>
  );
}

/**
 * RotasSpinner - Tenet-inspired loading spinner
 */
interface RotasSpinnerProps {
  inverted?: boolean;
  size?: 'small' | 'medium' | 'large';
}

export function RotasSpinner({ inverted = false, size = 'medium' }: RotasSpinnerProps) {
  const sizeClass = size === 'small' ? 'rotas-spinner-sm' : size === 'large' ? 'rotas-spinner-lg' : '';

  return (
    <div className={`rotas-spinner ${inverted ? 'inverted' : ''} ${sizeClass}`} />
  );
}

export default TemporalIndicator;
