import './Progress.css';

interface ProgressProps {
  percent: number;
  throughput?: string;
  status: 'pending' | 'copying' | 'uploading' | 'verifying' | 'complete' | 'failed';
}

function Progress({ percent, throughput, status }: ProgressProps) {
  const statusLabels: Record<string, string> = {
    pending: 'Pending',
    copying: 'Inverting (SMB)',
    uploading: 'Inverting (HTTP)',
    verifying: 'Verifying',
    complete: 'Complete',
    failed: 'Failed',
  };

  return (
    <div className={`progress-container status-${status}`}>
      <div className="progress-header">
        <span className="progress-status">{statusLabels[status]}</span>
        {throughput && <span className="progress-throughput">{throughput}</span>}
      </div>
      <div className="progress-bar">
        <div
          className="progress-fill"
          style={{ width: `${Math.min(100, Math.max(0, percent))}%` }}
        />
      </div>
      <div className="progress-percent">{percent.toFixed(1)}%</div>
    </div>
  );
}

export default Progress;
