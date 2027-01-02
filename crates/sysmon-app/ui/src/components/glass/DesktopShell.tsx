import { useEffect, useRef, useState } from 'react';
import { version } from '../../../package.json';
import { useSaveExport, type Notify } from '../../hooks/useExports';
import { useIsMobile } from '../../hooks/useIsMobile';
import { usePlayback } from '../../hooks/usePlayback';
import type { FetchProcessDetails } from '../../hooks/useProcessDetails';
import type { UpdateStore } from '../../hooks/useTelemetry';
import { openHud } from '../../ipc/desktop';
import type { MergedProcessRow } from '../../ipc/types';
import { exportFileName, processesCsv } from '../../utils/exporters';
import { formatUptime } from '../../utils/format';
import { PRIVILEGE_LABELS } from '../../utils/privilege';
import { ProcessWorkspace } from '../ProcessWorkspace';
import { Icon, type IconName } from './icons';
import { NetworkPage } from './NetworkPage';
import { OverviewPage } from './OverviewPage';
import { PerformancePage } from './PerformancePage';
import { PlaybackBar } from './PlaybackBar';
import { PrivilegesPage } from './PrivilegesPage';
import { DEFAULT_REPORT_FRAMES, ReportDrawer } from './ReportDrawer';
import type { Page, PageProps } from './types';

const PAGES: readonly [Page, IconName][] = [
  ['Overview', 'overview'],
  ['Performance', 'performance'],
  ['Network', 'network'],
  ['Processes', 'processes'],
  ['Privileges', 'privileges'],
];

interface DesktopShellProps extends Omit<PageProps, 'onInspect'> {
  update: UpdateStore;
  streamError: string | null;
  isDemo: boolean;
  fetchDetails: FetchProcessDetails;
  notify: Notify;
}

export function DesktopShell({
  view,
  update,
  streamError,
  isDemo,
  fetchDetails,
  onAction,
  notify,
}: DesktopShellProps) {
  const [page, setPage] = useState<Page>('Overview');
  const [searchQuery, setSearchQuery] = useState('');
  const [selectedKey, setSelectedKey] = useState<string | null>(null);
  const [groupByContainer, setGroupByContainer] = useState(false);
  const [isReportOpen, setIsReportOpen] = useState(false);
  const [reportFrames, setReportFrames] = useState(DEFAULT_REPORT_FRAMES);
  const searchRef = useSlashFocus();
  const isMobile = useIsMobile();
  const playback = usePlayback(view, update);
  const save = useSaveExport(notify);

  const inspect = (row: MergedProcessRow) => {
    setSelectedKey(row.keyString);
    setPage('Processes');
  };
  const exportProcesses = () =>
    void save(
      exportFileName('processes', view.inspectedFrameSeq ?? 0, 'csv'),
      processesCsv(view.rows, view.capabilities),
    );
  const showHud = () => openHud().catch((err) => notify(`Could not open the mini HUD: ${String(err)}`));
  const pageProps: PageProps = { view, onAction, onInspect: inspect };
  const hasFrames = view.current !== null;
  const privilegeMode = view.capabilities?.privilege_mode;

  return (
    <div className="glass glass-shell">
      <header className="panel app-header">
        <div className="brand">
          <Icon name="chip" size={22} />
          <strong>sysmon</strong>
          <span className="muted">v{version}</span>
          <StreamBadge isDemo={isDemo} isLive={playback.isLive} hasFailed={streamError !== null} />
        </div>
        <span className="chip frame-chip num" data-testid="frame-counter">
          Frame #{view.inspectedFrameSeq?.toLocaleString('en-US') ?? '–'} · Step{' '}
          {view.stepMs === null ? '–' : `${view.stepMs}ms`}
        </span>
        <div className="header-actions">
          <button
            type="button"
            className="glass-btn"
            data-testid="privilege-badge"
            title="What sysmon may read and control"
            onClick={() => setPage('Privileges')}
          >
            {privilegeMode ? PRIVILEGE_LABELS[privilegeMode] : 'Connecting'}
          </button>
          <button type="button" className="glass-btn" onClick={() => void showHud()}>
            <Icon name="hud" size={14} /> Mini HUD
          </button>
          <button
            type="button"
            className="glass-btn"
            disabled={!hasFrames}
            title="Save the processes of this frame"
            onClick={exportProcesses}
          >
            <Icon name="download" size={14} /> Export CSV
          </button>
          <button
            type="button"
            className="glass-btn"
            aria-expanded={isReportOpen}
            onClick={() => setIsReportOpen(!isReportOpen)}
          >
            <Icon name="report" size={14} /> System Report (Last {reportFrames} frames)
          </button>
          <label className="search">
            <Icon name="search" size={14} />
            <input
              ref={searchRef}
              type="search"
              placeholder="Search (/)"
              aria-label="Filter processes"
              autoCorrect="off"
              autoCapitalize="off"
              spellCheck={false}
              value={searchQuery}
              onChange={(e) => {
                setSearchQuery(e.target.value);
                setPage('Processes');
              }}
            />
          </label>
        </div>
      </header>

      <div className="glass-body">
        <aside className="panel sidebar">
          <nav aria-label="Pages">
            {PAGES.map(([name, icon]) => (
              <button
                key={name}
                type="button"
                className="nav-item"
                aria-current={page === name ? 'page' : undefined}
                onClick={() => setPage(name)}
              >
                <Icon name={icon} />
                {name}
              </button>
            ))}
          </nav>
          <dl className="sidebar__status num">
            {/* macOS/packaging/test.sh waits for this count on the screen. */}
            <StatusLine name="Running" value={`${view.rows.length} processes`} />
            <StatusLine name="Uptime" value={formatUptime(view.system?.uptime_secs ?? 0)} />
            <StatusLine name="PID cache" value={`${view.cachedPids} cached`} />
            <StatusLine
              name="Network probe"
              value={view.capabilities?.has_per_pid_network ? 'Active' : 'Off'}
              isGood={view.capabilities?.has_per_pid_network}
            />
          </dl>
        </aside>

        <div className="page">
          {streamError ? (
            <p className="stream-error" role="alert">
              No telemetry: {streamError}
            </p>
          ) : null}
          {page === 'Overview' ? <OverviewPage {...pageProps} /> : null}
          {page === 'Performance' ? <PerformancePage {...pageProps} /> : null}
          {page === 'Network' ? <NetworkPage {...pageProps} fetchDetails={fetchDetails} /> : null}
          {page === 'Privileges' ? <PrivilegesPage view={view} /> : null}
          {page === 'Processes' ? (
            <>
              <div className="page-head">
                <h1 className="page-title">Processes</h1>
                <span className="chip num">{view.rows.length} running</span>
                {!isMobile ? (
                  <button
                    type="button"
                    className="glass-btn"
                    aria-pressed={groupByContainer}
                    onClick={() => setGroupByContainer(!groupByContainer)}
                  >
                    Group by container or service
                  </button>
                ) : null}
              </div>
              <ProcessWorkspace
                view={view}
                searchQuery={searchQuery}
                isMobile={isMobile}
                groupByContainer={groupByContainer}
                selectedKey={selectedKey}
                onSelectKey={setSelectedKey}
                fetchDetails={fetchDetails}
                onAction={onAction}
              />
            </>
          ) : null}
        </div>

        {isReportOpen ? (
          <ReportDrawer
            view={view}
            frameCount={reportFrames}
            onFrameCountChange={setReportFrames}
            onSave={(fileName, contents) => void save(fileName, contents)}
            onClose={() => setIsReportOpen(false)}
          />
        ) : null}
      </div>

      <PlaybackBar view={view} playback={playback} />
    </div>
  );
}

interface StreamBadgeProps {
  isDemo: boolean;
  isLive: boolean;
  hasFailed?: boolean;
}

export function StreamBadge({ isDemo, isLive, hasFailed = false }: StreamBadgeProps) {
  if (hasFailed) {
    return <span className="stream-badge stream-badge--failed">NO DATA</span>;
  }
  if (!isLive) {
    return <span className="stream-badge stream-badge--paused">PAUSED</span>;
  }
  return <span className="stream-badge">{isDemo ? 'DEMO DATA' : 'LIVE IPC'}</span>;
}

function StatusLine({ name, value, isGood = false }: { name: string; value: string; isGood?: boolean }) {
  return (
    <div>
      <dt>{name}:</dt>
      <dd className={isGood ? 'good' : ''}>{value}</dd>
    </div>
  );
}

/** Pressing `/` outside a text field moves to the returned input. */
function useSlashFocus() {
  const ref = useRef<HTMLInputElement>(null);
  useEffect(() => {
    const handleKeyDown = (e: KeyboardEvent) => {
      const isTyping = e.target instanceof HTMLElement && e.target.matches('input, textarea, select');
      if (e.key === '/' && !isTyping && !e.metaKey && !e.ctrlKey) {
        e.preventDefault();
        ref.current?.focus();
      }
    };
    window.addEventListener('keydown', handleKeyDown);
    return () => window.removeEventListener('keydown', handleKeyDown);
  }, []);
  return ref;
}
