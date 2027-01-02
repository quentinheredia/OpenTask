import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const saveExport = vi.hoisted(() => vi.fn((name: string, _contents: string) => Promise.resolve(`/Downloads/${name}`)));
vi.mock('../ipc/desktop', () => ({
  saveExport,
  openHud: vi.fn(() => Promise.resolve()),
  closeHud: vi.fn(() => Promise.resolve()),
  setHudPinned: vi.fn(() => Promise.resolve()),
  showMain: vi.fn(() => Promise.resolve()),
}));

import { App } from '../App';
import { Hud } from '../components/glass/Hud';
import { smoothPath } from '../components/glass/chartPath';

const button = (name: string | RegExp) => screen.getByRole('button', { name });
const frame = () => screen.getByTestId('frame-counter').textContent;
const settle = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms));

// Without Tauri the app shows its demo data, which fills the buffer at once.
describe('the desktop shell', () => {
  const originalWidth = window.innerWidth;

  beforeEach(() => {
    vi.useFakeTimers();
    window.innerWidth = 1344;
  });
  afterEach(() => {
    vi.useRealTimers();
    window.innerWidth = originalWidth;
    saveExport.mockClear();
  });

  it('opens on the overview, with the top process of each metric', () => {
    render(<App />);
    expect(screen.getByText('DEMO DATA')).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'CPU' })).toHaveTextContent('Top: rustc (PID 12048)');
    expect(screen.getByRole('region', { name: 'Network' })).toHaveTextContent('Top: firefox (PID 3412)');
  });

  it('says how many processes run, which the macOS package test reads', () => {
    render(<App />);
    expect(screen.getByText(/^[1-9]\d+ processes$/)).toBeInTheDocument();
  });

  it('does not offer to switch the operating system', () => {
    render(<App />);
    for (const os of ['Linux', 'Windows', 'macOS', 'Android']) {
      expect(screen.queryByRole('button', { name: os })).toBeNull();
    }
  });

  it('counts frames, and stops while paused', async () => {
    render(<App />);
    expect(frame()).toBe('Frame #119 · Step 500ms');
    await settle(1000);
    expect(frame()).toContain('#121');

    fireEvent.click(button('Pause'));
    await settle(1000);
    expect(frame()).toContain('#121');
    fireEvent.click(button('Previous frame'));
    expect(frame()).toContain('#120');
    fireEvent.click(button('Play'));
    await settle(1000);
    expect(frame()).toContain('#122');
    fireEvent.click(button('Return to LIVE'));
    expect(frame()).toContain('#125');
  });

  it('kills from a list only on the second click', () => {
    render(<App />);
    const cpu = within(screen.getByRole('region', { name: 'CPU' }));
    fireEvent.click(cpu.getByRole('button', { name: /Expand PIDs/ }));
    fireEvent.click(cpu.getByRole('button', { name: 'Kill rustc (PID 12048)' }));
    act(() => void vi.advanceTimersByTime(500));
    expect(cpu.getByRole('list')).toHaveTextContent('rustc');
    fireEvent.click(cpu.getByRole('button', { name: 'Confirm killing rustc (PID 12048)' }));
    act(() => void vi.advanceTimersByTime(500));
    expect(cpu.getByRole('list')).not.toHaveTextContent('rustc');
  });

  it('forgets an unconfirmed kill', async () => {
    render(<App />);
    fireEvent.click(screen.getAllByRole('button', { name: /Expand PIDs/ })[0]);
    fireEvent.click(button('Kill rustc (PID 12048)'));
    await settle(3100);
    expect(button('Kill rustc (PID 12048)')).toBeInTheDocument();
  });

  it('exports the processes of the frame shown', async () => {
    render(<App />);
    fireEvent.click(button('Export CSV'));
    await settle();
    const [name, contents] = saveExport.mock.calls[0];
    expect(name).toMatch(/^sysmon-processes-frame-119-.*\.csv$/);
    expect(contents).toContain('12048,rustc,developer');
    expect(screen.getByRole('status')).toHaveTextContent(`Saved /Downloads/${name}`);
  });

  it('reports on the number of frames asked for', async () => {
    render(<App />);
    fireEvent.click(button(/System Report/));
    const dialog = within(screen.getByRole('dialog', { name: 'Generate system report' }));
    fireEvent.click(dialog.getByRole('button', { name: '20' }));
    fireEvent.click(dialog.getByLabelText('Every frame (.csv)'));
    fireEvent.click(dialog.getByLabelText('Network'));
    fireEvent.click(dialog.getByRole('button', { name: 'Export CSV' }));
    await settle();
    const rows = saveExport.mock.calls[0][1].trimEnd().split('\r\n');
    expect(rows).toHaveLength(21);
    expect(rows[0]).not.toContain('net_');
    expect(button('System Report (Last 20 frames)')).toBeInTheDocument();

    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('searches from any page', () => {
    render(<App />);
    fireEvent.keyDown(document.body, { key: '/' });
    const search = screen.getByRole('searchbox', { name: 'Filter processes' });
    expect(search).toHaveFocus();
    fireEvent.change(search, { target: { value: 'firefox' } });
    expect(screen.getAllByTestId('process-row')).toHaveLength(1);
  });

  it.each([
    ['Performance', 'Per-core utilization'],
    ['Network', 'Rates per process'],
    ['Privileges', 'What sysmon can do now'],
  ])('shows the %s page', async (page, heading) => {
    render(<App />);
    fireEvent.click(button(page));
    await settle();
    expect(screen.getByRole('heading', { name: heading })).toBeInTheDocument();
    expect(document.body.textContent).not.toMatch(/NaN|undefined|Infinity/);
  });

  it('shows the same readings in the HUD, and saves from it', async () => {
    render(<Hud />);
    fireEvent.click(within(screen.getByRole('region', { name: 'CPU' })).getByRole('button'));
    expect(screen.getByRole('region', { name: 'CPU' })).toHaveTextContent('12012cargo');
    fireEvent.click(button('Save a report of the last 60 frames'));
    await settle();
    expect(saveExport.mock.calls[0][1]).toContain('(60)');
  });
});

it('draws a line that stays between its points', () => {
  const ys = [0, 90, 88, 10, 10, 60];
  const path = smoothPath(ys.map((y, i) => ({ x: i * 10, y })));
  const drawn = [...path.matchAll(/,(-?[\d.]+)/g)].map((match) => Number(match[1]));
  expect(Math.min(...drawn)).toBeGreaterThanOrEqual(0);
  expect(Math.max(...drawn)).toBeLessThanOrEqual(90);
});
