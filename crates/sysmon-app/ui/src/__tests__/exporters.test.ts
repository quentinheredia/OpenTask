import { describe, expect, it } from 'vitest';
import { createDemoSnapshot } from '../ipc/demo';
import { TelemetryStore } from '../store/telemetryStore';
import {
  exportFileName,
  framesCsv,
  processesCsv,
  reportMarkdown,
  summarizeFrames,
} from '../utils/exporters';
import { rateScale } from '../utils/metrics';

const NONE = new Set<number>();
const ALL = { cpu: true, mem: true, disk: true, net: true };

function demoView(frames = 3) {
  const store = new TelemetryStore();
  for (let tick = 0; tick < frames; tick += 1) {
    store.ingestSnapshot(createDemoSnapshot(tick, NONE, NONE), tick * 500);
  }
  return store.getViewState();
}

const lines = (csv: string) => csv.trimEnd().split('\r\n');

describe('exports', () => {
  it('has a row per process, and leaves missing readings empty', () => {
    const view = demoView();
    const [header, ...rows] = lines(processesCsv(view.rows, view.capabilities));
    expect(header.split(',')).toHaveLength(13);
    expect(rows).toHaveLength(view.rows.length);
    const withheld = rows.find((row) => row.includes(',?,'));
    expect(withheld).toMatch(/,\?,,,,,,0,0,$/);

    const offline = processesCsv(view.rows, { ...view.capabilities!, has_per_pid_network: false });
    expect(lines(offline)[1]).toMatch(/,,,14$/);
  });

  it('quotes text, and defuses names that a spreadsheet would run', () => {
    const view = demoView();
    const row = { ...view.rows[0], name: '=HYPERLINK("http://x","y")' };
    expect(processesCsv([row], view.capabilities)).toContain(`"'=HYPERLINK(""http://x"",""y"")"`);
  });

  it('has a row per frame, with only the metrics asked for', () => {
    const csv = framesCsv(demoView().points, { ...ALL, mem: false, disk: false, net: false });
    expect(lines(csv)).toHaveLength(4);
    expect(lines(csv)[0]).toBe('frame,time,cpu_percent');
    expect(lines(csv)[2]).toMatch(/^1,1970-01-01T00:00:00\.500Z,[\d.]+$/);
  });

  it('says what was not measured instead of reporting 0', () => {
    const points = demoView().points.map((point) => ({ ...point, netRxBps: null, netTxBps: null }));
    expect(summarizeFrames(points, ALL).find(({ id }) => id === 'net')?.stats).toBeNull();
    expect(reportMarkdown(points, [], ALL)).toContain('| Network | not measured |');
  });

  it('names the heaviest processes in the report', () => {
    const view = demoView();
    const report = reportMarkdown(view.points, view.rows, ALL);
    expect(report).toContain('Frames 0 to 2 (3)');
    expect(report).toContain('| 12048 | rustc |');
  });

  it('names files as the desktop shell accepts them', () => {
    expect(exportFileName('report', 12, 'csv')).toMatch(/^[A-Za-z0-9_-]+\.csv$/);
  });

  it('scales rate charts to a round number above the readings', () => {
    const MIB = 1024 ** 2;
    expect(rateScale([])).toBe(1024);
    expect(rateScale([142 * MIB])).toBe(256 * MIB);
    expect(rateScale([1024 * MIB])).toBe(1024 * MIB);
  });
});
