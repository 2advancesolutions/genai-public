// Talks to the Rust side through Tauri. In a normal browser (for previews and tests) it falls
// back to a small in-memory mock, so the screens can be checked without the desktop app.
import { invoke } from '@tauri-apps/api/core';
import { listen, UnlistenFn } from '@tauri-apps/api/event';

export interface Profile {
  id: number;
  name: string;
  role: 'admin' | 'user';
  createdAt: number;
  lastUsedAt: number | null;
  browserCount: number;
  desktopCount: number;
}

export interface Slot {
  number: number;
  desktop: number;
  x: number;
  y: number;
  w: number;
  h: number;
  urls: string[];
  image: string | null;
  thumb?: string | null;
}

export interface Check {
  id: string;
  ok: boolean;
  title: string;
  detail: string;
  fix: string | null;
  fixLabel: string | null;
}

export interface LiveBrowser {
  number: number;
  windowId: number;
  desktop: number | null;
  onCurrentDesktop: boolean;
  bounds: { x: number; y: number; width: number; height: number };
  title: string;
  url: string;
  image: string | null;
  tabs: number;
  minimized: boolean;
}

export interface RestoreItem {
  number: number;
  desktop: number;
  landedOn: number | null;
  ok: boolean;
  note: string | null;
}

export interface RestoreReport {
  alreadyOpen: number;
  opened: number;
  total: number;
  switchedDesktops: boolean;
  items: RestoreItem[];
  notes: string[];
}

export interface AppInfo {
  version: string;
  os: 'macos' | 'windows' | 'other';
  dataDir: string;
  voice: boolean;
}

export interface Progress {
  done: number;
  total: number;
  message: string;
}

export interface Recap {
  sessionId: number;
  text: string;
  when: string;
  seconds: number;
  topHosts: [string, number][];
  lastTitle: string | null;
  lastHost: string | null;
  lastBrowser: number | null;
  lastDesktop: number | null;
}

export interface Card {
  id: number;
  name: string;
  role: 'admin' | 'user';
  securityLevel: number;
  securityLabel: string;
  appSeconds: number;
  openSeconds: number;
  focusedSeconds: number;
  activeSeconds: number;
  sessions: number;
  lastActive: number | null;
  topSite: string | null;
  memories: number;
  samples: number;
  visits: number;
  readiness: number;
}

export interface Overview {
  cards: Card[];
  totals: { profiles: number; samples: number; memories: number; visits: number; observedSeconds: number };
}

export interface SiteStat {
  host: string;
  title: string | null;
  open: number;
  focused: number;
  active: number;
  visits: number;
  peakHour: number | null;
}

export interface DayStat {
  day: string;
  label: string;
  active: number;
  focused: number;
  visits: number;
  guesses: number;
  accuracy: number | null;
}

export interface SessionView {
  id: number;
  startedAt: number;
  endedAt: number;
  seconds: number;
  active: number;
  topHosts: [string, number][];
  summary: string;
  byClaude: boolean;
  current: boolean;
}

export interface Transition {
  from: string;
  to: string;
  count: number;
  probability: number;
}

export interface Insights {
  card: Card;
  firstSeen: number | null;
  sites: SiteStat[];
  heatActive: number[][];
  heatVisits: number[][];
  days: DayStat[];
  desktops: [number, number][];
  browsers: [number, number][];
  sessions: SessionView[];
  transitions: Transition[];
  transitionsSeen: number;
  prediction: { last: string | null; next: [string, number][]; hit1: number | null; hit3: number | null; evaluated: number };
  readiness: { label: string; value: number; detail: string }[];
  memoryKinds: [string, number][];
  facts: string[];
  persona: string | null;
}

export interface MapPoint {
  id: number;
  kind: string;
  label: string;
  text: string;
  weight: number;
  x: number;
  y: number;
  cluster: number;
  neighbors: [number, number][];
}

export interface VectorMap {
  points: MapPoint[];
  clusters: { id: number; label: string; x: number; y: number; size: number }[];
  dims: number;
  variance: [number, number];
  total: number;
}

export interface BrainStatus {
  ok: boolean;
  engine: 'anthropic-api' | 'claude-code' | 'none';
  model: string | null;
  detail: string;
  hasApiKey: boolean;
  claudeCode: boolean;
}

export interface ToolView {
  name: string;
  description: string;
  acts: boolean;
  policy: 'auto' | 'ask' | 'always' | 'blocked';
}

export interface AgentView {
  id: string;
  name: string;
  role: string;
  color: string;
  tools: ToolView[];
  learns: string[];
  done: number;
  waiting: number;
  declined: number;
  level: number;
  xp: number;
  nextXp: number;
}

export interface Routine {
  id: number;
  kind: string;
  key: string;
  label: string;
  url: string;
  support: number;
  sessions: number;
  confidence: number;
  score: number;
  rank: number | null;
  status: 'watching' | 'ready' | 'active' | 'dismissed' | 'never';
  browser: number | null;
  autoRuns: number;
  lastSeen: number | null;
  threshold: number;
}

export interface ActionView {
  id: number;
  agent: string;
  agentName: string;
  tool: string;
  args: Record<string, unknown>;
  why: string | null;
  status: 'proposed' | 'running' | 'done' | 'failed' | 'declined' | 'blocked';
  result: string | null;
  image: string | null;
  path: string | null;
  routineId: number | null;
  createdAt: number;
  canAlways: boolean;
}

export interface TeamStep {
  agent: string;
  agentName: string;
  task: string;
  reply: string;
  actions: ActionView[];
}

export interface TeamReply {
  reply: string;
  steps: TeamStep[];
  actions: ActionView[];
}

export interface TeamProgress {
  thread: string;
  stage: 'thinking' | 'delegate' | 'tool' | 'done';
  agent: string;
  text: string;
}

export interface AgentsOverview {
  agents: AgentView[];
  routines: Routine[];
  threshold: number;
  feed: ActionView[];
  securityLevel: number;
  securityLabel: string;
  folder: string;
}

export interface Briefing {
  greeting: string;
  done: ActionView[];
  proposals: Routine[];
  watching: Routine[];
  threshold: number;
}

export interface SystemInfo {
  profiles: number;
  sessions: number;
  samples: number;
  visits: number;
  memories: number;
  memoryKinds: [string, number][];
  facts: number;
  routines: number;
  automations: number;
  actions: number;
  waiting: number;
  events: number;
  dbBytes: number;
  dims: number;
  voiceModel: boolean;
  claudeCode: boolean;
  apiKey: boolean;
  lastAction: string | null;
}

export const inApp = typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;

function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  return inApp ? invoke<T>(cmd, args) : mock<T>(cmd, args ?? {});
}

export function on<T>(event: string, handler: (payload: T) => void): Promise<UnlistenFn> {
  if (!inApp) return Promise.resolve(() => {});
  return listen<T>(event, (e) => handler(e.payload));
}

export function errorText(e: unknown): string {
  if (typeof e === 'string') return e;
  if (e instanceof Error) return e.message;
  return 'Something went wrong.';
}

export const api = {
  appInfo: () => call<AppInfo>('app_info'),
  checks: (profileId: number | null) => call<Check[]>('setup_checks', { profileId }),
  runFix: (action: string, profileId: number | null) => call<Check[]>('run_fix', { action, profileId }),
  profiles: () => call<Profile[]>('list_profiles'),
  createProfile: (name: string, role: string) => call<Profile>('create_profile', { name, role }),
  deleteProfile: (profileId: number) => call<void>('delete_profile', { profileId }),
  selectProfile: (profileId: number) =>
    call<{ profile: Profile; browsersOpen: number; recap: Recap | null }>('select_profile', { profileId }),
  learningOverview: () => call<Overview>('learning_overview'),
  learningProfile: (profileId: number) => call<Insights>('learning_profile', { profileId }),
  vectorMap: (profileId: number) => call<VectorMap>('vector_map', { profileId }),
  setSecurityLevel: (profileId: number, level: number) => call<void>('set_security_level', { profileId, level }),
  brainStatus: () => call<BrainStatus>('brain_status'),
  setApiKey: (key: string | null) => call<BrainStatus>('set_api_key', { key }),
  ask: (question: string, profileId: number | null, thread: string) =>
    call<{ text: string; engine: string; model: string }>('chat_ask', { question, profileId, thread }),
  reflect: (profileId: number, sessionId: number | null) =>
    call<{ summary: string; facts: string[]; persona: string | null }>('reflect_session', { profileId, sessionId }),
  teamChat: (question: string, profileId: number | null, thread: string) => call<TeamReply>('team_chat', { question, profileId, thread }),
  agentChat: (question: string, agent: string, profileId: number | null, thread: string) =>
    call<{ reply: string; agent: string; actions: ActionView[] }>('agent_chat', { question, agent, profileId, thread }),
  agentDecide: (actionId: number, decision: 'allow' | 'always' | 'deny') =>
    call<{ action: ActionView; reply: string | null }>('agent_decide', { actionId, decision }),
  agentsLogin: (profileId: number) => call<Briefing>('agents_login', { profileId }),
  routineDecide: (routineId: number, decision: 'always' | 'once' | 'later' | 'never' | 'stop' | 'watch') =>
    call<{ routine: Routine; action: ActionView | null }>('routine_decide', { routineId, decision }),
  agentsOverview: (profileId: number) => call<AgentsOverview>('agents_overview', { profileId }),
  setRoutineThreshold: (logins: number) => call<void>('set_routine_threshold', { logins }),
  setToolAlways: (profileId: number, tool: string, on: boolean) => call<void>('set_tool_always', { profileId, tool, on }),
  revealFile: (path: string) => call<void>('reveal_file', { path }),
  systemOverview: () => call<SystemInfo>('system_overview'),
  voiceStatus: () => call<{ ready: boolean; recording: boolean; handsFree?: boolean }>('voice_status'),
  voicePrepare: () => call<void>('voice_prepare'),
  voiceStart: () => call<void>('voice_start'),
  voiceStop: () => call<{ text: string; seconds: number }>('voice_stop'),
  slots: (profileId: number) => call<Slot[]>('get_slots', { profileId }),
  saveSlots: (profileId: number, slots: Slot[]) => call<Slot[]>('save_slots', { profileId, slots }),
  openBrowsers: (profileId: number, replace: boolean) => call<RestoreReport>('open_browsers', { profileId, replace }),
  saveLayout: (profileId: number) => call<{ saved: boolean; slots: Slot[] }>('save_layout', { profileId }),
  listBrowsers: (profileId: number, flash: boolean, announce: boolean) =>
    call<LiveBrowser[]>('list_browsers', { profileId, flash, announce }),
  applyImage: (args: { profileId: number; windowId?: number; slotNumber?: number; fileName: string; dataBase64: string }) =>
    call<{ message: string; slots: Slot[] }>('apply_image', args),
  setVoice: (on: boolean) => call<void>('set_voice', { on }),
  speak: (text: string, agent: string = 'geniq', queue = false) => call<void>('speak', { text, agent, queue }),
  stopSpeaking: () => call<void>('stop_speaking'),
  greet: (profileId: number) => call<{ text: string; byClaude: boolean }>('greet', { profileId }),
  teamChatWithNote: (question: string, profileId: number | null, thread: string, note: string | null) =>
    call<TeamReply>('team_chat_with_note', { question, profileId, thread, note }),
  voiceHandsFree: (on: boolean) => call<void>('voice_hands_free', { on }),
  openExternal: (target: string) => call<void>('open_external', { target }),
};

// ---------------- mock (browser preview only) ----------------

const wait = (ms: number) => new Promise((r) => setTimeout(r, ms));
const now = () => Math.floor(Date.now() / 1000);
const defaultSlots = (): Slot[] => [
  { number: 1, desktop: 1, x: 0, y: 0, w: 0.5, h: 1, urls: ['https://mail.google.com'], image: null },
  { number: 2, desktop: 1, x: 0.5, y: 0, w: 0.5, h: 1, urls: [], image: null },
  { number: 3, desktop: 2, x: 0, y: 0, w: 0.5, h: 1, urls: ['https://github.com'], image: null },
  { number: 4, desktop: 2, x: 0.5, y: 0, w: 0.5, h: 1, urls: [], image: 'demo', thumb: mockThumb() },
];
const db = {
  profiles: [
    { id: 1, name: 'admin', role: 'admin', createdAt: now() - 86400, lastUsedAt: now() - 7200, browserCount: 4, desktopCount: 2 },
  ] as Profile[],
  slots: new Map<number, Slot[]>([[1, defaultSlots()]]),
  open: 0,
  voice: true,
};

function mockAction(id: number, agent: string, tool: string, args: Record<string, unknown>, status: ActionView['status'], why: string | null, result: string | null = null, image: string | null = null, path: string | null = null): ActionView {
  const names: Record<string, string> = { geniq: 'GENIQ', observer: 'Observer', navigator: 'Navigator', scribe: 'Scribe', analyst: 'Analyst' };
  return { id, agent, agentName: names[agent] ?? agent, tool, args, why, status, result, image, path, routineId: null, createdAt: now() - 120, canAlways: true };
}

function mockRoutines(): Routine[] {
  return [
    { id: 1, kind: 'login', key: 'bestbuy.com', label: 'Opens bestbuy.com after logging in', url: 'https://www.bestbuy.com/', support: 10, sessions: 12, confidence: 0.83, score: 1.92, rank: 1, status: 'ready', browser: 1, autoRuns: 0, lastSeen: now() - 3600, threshold: 10 },
    { id: 2, kind: 'login', key: 'mail.google.com', label: 'Opens mail.google.com after logging in', url: 'https://mail.google.com/', support: 6, sessions: 12, confidence: 0.5, score: 1.1, rank: 2, status: 'watching', browser: 2, autoRuns: 0, lastSeen: now() - 7200, threshold: 10 },
    { id: 3, kind: 'login', key: 'github.com', label: 'Opens github.com after logging in', url: 'https://github.com/', support: 4, sessions: 12, confidence: 0.33, score: 0.7, rank: 3, status: 'watching', browser: 3, autoRuns: 0, lastSeen: now() - 9000, threshold: 10 },
  ];
}

function mockAgents(): AgentsOverview {
  const t = (name: string, acts: boolean, policy: ToolView['policy'], description = ''): ToolView => ({ name, description, acts, policy });
  return {
    securityLevel: 3,
    securityLabel: 'Level 3 · Admin',
    folder: '~/Documents/GENIQ/admin',
    threshold: 10,
    routines: mockRoutines(),
    agents: [
      { id: 'geniq', name: 'GENIQ', role: 'The team lead. The only one you talk to: it answers, or brings in the right teammate and sums up.', color: '#7c8cff', tools: [t('open_url', true, 'ask'), t('search_web', false, 'auto'), t('screenshot', true, 'ask'), t('save_note', true, 'always')], learns: ['14 questions answered', 'Knows 142 memories about admin'], done: 6, waiting: 1, declined: 0, level: 3, xp: 102, nextXp: 225 },
      { id: 'observer', name: 'Observer', role: 'Watches how you work, finds routines and suggests what to automate.', color: '#00a888', tools: [t('remember', false, 'auto')], learns: ['3,400 activity samples, 12 logins watched', 'Top routine: bestbuy.com (10 of 12 logins)', '96 habit steps · 0 automations on'], done: 0, waiting: 0, declined: 0, level: 3, xp: 84, nextXp: 225 },
      { id: 'navigator', name: 'Navigator', role: 'Works the browsers and the web: opens, searches and reads pages.', color: '#338ced', tools: [t('open_url', true, 'ask'), t('search_web', false, 'auto'), t('read_page', false, 'auto'), t('open_browsers', true, 'ask')], learns: ['8 sites known, favourite github.com', '3 pages opened · 4 searches · 2 pages read'], done: 9, waiting: 1, declined: 1, level: 3, xp: 106, nextXp: 225 },
      { id: 'scribe', name: 'Scribe', role: 'Captures and keeps things: screenshots and notes in your GENIQ folder.', color: '#e76624', tools: [t('screenshot', true, 'ask'), t('save_note', true, 'always'), t('list_files', false, 'auto')], learns: ['2 notes · 3 screenshots saved', 'Folder: Documents/GENIQ/admin'], done: 5, waiting: 0, declined: 0, level: 2, xp: 50, nextXp: 100 },
      { id: 'analyst', name: 'Analyst', role: 'Answers questions about how people work, and remembers what matters.', color: '#b79bff', tools: [t('remember', false, 'auto')], learns: ['7 facts · 3 sessions reflected', 'A night-time builder who reviews code on GitHub…'], done: 2, waiting: 0, declined: 0, level: 3, xp: 85, nextXp: 225 },
    ],
    feed: [
      mockAction(503, 'scribe', 'screenshot', { browser: 1 }, 'done', 'You asked for a screenshot', 'Saved a screenshot of Browser 1.', mockThumb(), '~/Documents/GENIQ/admin/Screenshots/shot.png'),
      mockAction(501, 'navigator', 'open_url', { url: 'https://www.bestbuy.com/', browser: 1 }, 'proposed', 'You asked me to open Best Buy'),
      mockAction(502, 'navigator', 'search_web', { query: 'PS5 price Best Buy' }, 'done', 'Find the current price', '1. PlayStation 5 Console – $449.99'),
      mockAction(500, 'navigator', 'open_url', { url: 'https://example.com' }, 'declined', 'Example'),
    ],
  };
}

function mockCard(id: number, name: string, role: 'admin' | 'user', level: number, readiness: number): Card {
  return {
    id, name, role, securityLevel: level, securityLabel: level === 3 ? 'Level 3 · Admin' : 'Level 2 · Standard',
    appSeconds: id === 1 ? 18400 : 5200, openSeconds: id === 1 ? 52000 : 9200, focusedSeconds: id === 1 ? 14100 : 3100,
    activeSeconds: id === 1 ? 9800 : 2200, sessions: id === 1 ? 9 : 3, lastActive: now() - (id === 1 ? 600 : 86400 * 2),
    topSite: id === 1 ? 'github.com' : 'figma.com', memories: id === 1 ? 142 : 44, samples: id === 1 ? 3400 : 720,
    visits: id === 1 ? 760 : 172, readiness,
  };
}

function mockInsights(id: number): Insights {
  const card = mockCard(id, id === 1 ? 'admin' : 'Studio', id === 1 ? 'admin' : 'user', id === 1 ? 3 : 2, id === 1 ? 0.42 : 0.18);
  const hosts = ['github.com', 'docs.google.com', 'mail.google.com', 'claude.ai', 'stackoverflow.com', 'youtube.com', 'figma.com', 'calendar.google.com'];
  const seed = (i: number) => Math.abs(Math.sin(i * 12.9898) * 43758.5453) % 1;
  return {
    card,
    firstSeen: now() - 86400 * 12,
    sites: hosts.map((h, i) => ({ host: h, title: null, open: 9000 / (i + 1), focused: 4200 / (i + 1), active: 3000 / (i + 1), visits: Math.round(220 / (i + 1)), peakHour: 21 - i })),
    heatActive: Array.from({ length: 7 }, (_, d) => Array.from({ length: 24 }, (_, h) => (h >= 8 && h <= 23 ? Math.round(seed(d * 24 + h) * (h >= 20 ? 1800 : 700)) : 0))),
    heatVisits: Array.from({ length: 7 }, () => Array(24).fill(0)),
    days: Array.from({ length: 14 }, (_, i) => ({ day: `2026-11-${19 + i}`, label: `${i < 12 ? 11 : 12}/${i < 12 ? 19 + i : i - 11}`, active: Math.round(seed(i) * 5400), focused: 0, visits: 30, guesses: i > 3 ? 8 : 0, accuracy: i > 3 ? 0.3 + i * 0.03 : null })),
    desktops: [[1, 8200], [2, 4100], [4, 1800]],
    browsers: [[1, 5200], [2, 3900], [3, 3100], [4, 1900]],
    sessions: [
      { id: 9, startedAt: now() - 900, endedAt: now(), seconds: 900, active: 610, topHosts: [['github.com', 400], ['claude.ai', 200]], summary: 'Now: github.com and claude.ai', byClaude: false, current: true },
      { id: 8, startedAt: now() - 9000, endedAt: now() - 6900, seconds: 2100, active: 1700, topHosts: [['github.com', 1200], ['docs.google.com', 540]], summary: 'Reviewed pull requests on GitHub, then drafted the README in Google Docs.', byClaude: true, current: false },
    ],
    transitions: [
      { from: 'mail.google.com', to: 'github.com', count: 14, probability: 0.61 },
      { from: 'github.com', to: 'claude.ai', count: 11, probability: 0.38 },
      { from: 'claude.ai', to: 'github.com', count: 9, probability: 0.72 },
      { from: 'docs.google.com', to: 'github.com', count: 6, probability: 0.5 },
    ],
    transitionsSeen: 96,
    prediction: { last: 'github.com', next: [['claude.ai', 0.38], ['docs.google.com', 0.27], ['stackoverflow.com', 0.14]], hit1: 0.41, hit3: 0.68, evaluated: 74 },
    readiness: [
      { label: 'Time observed', value: 0.27, detail: '2 h 43 min of active use (goal: 10 h)' },
      { label: 'Sessions', value: 0.6, detail: '9 sessions (goal: 15)' },
      { label: 'Habits', value: 0.64, detail: '96 site-to-site steps seen (goal: 150)' },
      { label: 'Prediction', value: 0.68, detail: 'next site guessed right 68% of the time (top 3, 74 guesses)' },
      { label: 'Reflections', value: 0.3, detail: '6 facts written by Claude (goal: 20)' },
    ],
    memoryKinds: [['page', 80], ['site', 34], ['session', 9], ['habit', 12], ['fact', 7]],
    facts: ['Starts most evenings on GitHub before moving to Google Docs.', 'Keeps Claude open on Desktop 2 while coding on Desktop 1.'],
    persona: 'A night-time builder who reviews code on GitHub, drafts in Google Docs and checks ideas with Claude.',
  };
}

function mockMap(): VectorMap {
  const kinds = ['site', 'page', 'session', 'habit', 'fact'];
  const centers = [[-0.6, 0.4], [0.5, 0.5], [0.2, -0.6], [-0.4, -0.4]];
  const seed = (i: number) => Math.abs(Math.sin(i * 78.233) * 43758.5453) % 1;
  const points: MapPoint[] = Array.from({ length: 90 }, (_, i) => {
    const c = i % 4;
    return {
      id: i, kind: kinds[i % 5], label: ['github.com', 'Pull requests', 'Session today', 'mail → github', 'Codes at night'][i % 5] + ' ' + i,
      text: 'Example memory text ' + i, weight: 1 + seed(i) * 40,
      x: Math.max(-1, Math.min(1, centers[c][0] + (seed(i + 3) - 0.5) * 0.6)), y: Math.max(-1, Math.min(1, centers[c][1] + (seed(i + 7) - 0.5) * 0.6)),
      cluster: c, neighbors: [[(i + 4) % 90, 0.82], [(i + 8) % 90, 0.71]],
    };
  });
  return {
    points, total: 186, dims: 256, variance: [0.19, 0.12],
    clusters: [['github', 'pull'], ['google', 'docs'], ['mail', 'inbox'], ['claude', 'ideas']].map((l, i) => ({ id: i, label: l.join(' · '), x: centers[i][0], y: centers[i][1], size: 22 })),
  };
}

function mockThumb(): string {
  const svg = `<svg xmlns='http://www.w3.org/2000/svg' width='480' height='300'><defs><linearGradient id='g' x1='0' y1='0' x2='1' y2='1'><stop offset='0' stop-color='#f6a85b'/><stop offset='.55' stop-color='#c2477c'/><stop offset='1' stop-color='#2b1e5c'/></linearGradient></defs><rect width='480' height='300' fill='url(#g)'/><circle cx='360' cy='90' r='46' fill='#ffe3a8' opacity='.85'/><path d='M0 240 L120 170 L210 220 L320 150 L480 230 L480 300 L0 300Z' fill='#1a1236' opacity='.85'/></svg>`;
  return 'data:image/svg+xml;utf8,' + encodeURIComponent(svg);
}

async function mock<T>(cmd: string, a: Record<string, any>): Promise<T> {
  await wait(120);
  const slotsOf = (id: number) => db.slots.get(id) ?? [];
  const r = (v: unknown) => v as T;
  switch (cmd) {
    case 'app_info':
      return r({ version: '0.1.0', os: 'macos', dataDir: '~/Library/Application Support/com.deskmind.desktop', voice: db.voice });
    case 'setup_checks':
    case 'run_fix':
      return r([
        { id: 'chrome', ok: true, title: 'Google Chrome is installed', detail: '', fix: null, fixLabel: null },
        { id: 'accessibility', ok: true, title: 'GENIQ can switch desktops', detail: '', fix: null, fixLabel: null },
        { id: 'desktops', ok: true, title: 'You have 4 desktops', detail: '', fix: null, fixLabel: null },
        {
          id: 'shortcuts',
          ok: cmd === 'run_fix',
          title: 'Turn on the desktop shortcuts',
          detail: 'GENIQ moves between desktops with Control+1, Control+2 and so on. These are off now: Desktop 1, Desktop 2.',
          fix: 'enableShortcuts',
          fixLabel: 'Turn them on for me',
        },
        {
          id: 'rearrange',
          ok: false,
          title: 'Keep your desktops in order',
          detail: 'macOS is set to rearrange desktops by most recent use, so Desktop 2 can swap places. GENIQ can turn that off; the Dock restarts for a second.',
          fix: 'rearrangeOff',
          fixLabel: 'Turn it off for me',
        },
      ]);
    case 'list_profiles':
      return r(db.profiles.map((p) => ({ ...p, browserCount: slotsOf(p.id).length, desktopCount: new Set(slotsOf(p.id).map((s) => s.desktop)).size })));
    case 'create_profile': {
      if (!String(a['name']).trim()) throw 'Give the profile a name of 1 to 40 characters.';
      const p: Profile = { id: Date.now(), name: String(a['name']).trim(), role: a['role'] === 'admin' ? 'admin' : 'user', createdAt: now(), lastUsedAt: null, browserCount: 4, desktopCount: 2 };
      db.profiles.push(p);
      db.slots.set(p.id, defaultSlots().map((s) => ({ ...s, urls: [], image: null, thumb: null })));
      return r(p);
    }
    case 'delete_profile':
      db.profiles = db.profiles.filter((p) => p.id !== a['profileId']);
      return r(undefined);
    case 'select_profile': {
      const p = db.profiles.find((x) => x.id === a['profileId'])!;
      p.lastUsedAt = now();
      return r({
        profile: p,
        browsersOpen: db.open,
        recap: {
          sessionId: 3, when: 'today at 9:40 PM', seconds: 2100, topHosts: [['github.com', 1200], ['docs.google.com', 540]],
          text: 'Last time (today at 9:40 PM, 35 min) you were mostly on github.com and docs.google.com. You left off on “Pull requests · deskmind” in Browser 3 on Desktop 2.',
          lastTitle: 'Pull requests · deskmind', lastHost: 'github.com', lastBrowser: 3, lastDesktop: 2,
        },
      });
    }
    case 'learning_overview':
      return r({
        cards: [mockCard(1, 'admin', 'admin', 3, 0.42), mockCard(2, 'Studio', 'user', 2, 0.18)],
        totals: { profiles: 2, samples: 4120, memories: 186, visits: 932, observedSeconds: 61200 },
      });
    case 'learning_profile':
      return r(mockInsights(a['profileId']));
    case 'vector_map':
      return r(mockMap());
    case 'brain_status':
    case 'set_api_key':
      return r({ ok: true, engine: 'claude-code', model: 'claude-opus-5-5', detail: 'Claude Opus 5.5 through Claude Code (your Claude login)', hasApiKey: false, claudeCode: true });
    case 'chat_ask':
      await wait(900);
      return r({ text: 'Admin spends the most time on github.com: 1 h 5 min in front across 40 visits, mostly around 10 PM. Next is docs.google.com at 20 minutes.', engine: 'claude-code', model: 'claude-opus-5-5' });
    case 'reflect_session':
      await wait(900);
      return r({ summary: 'Reviewed pull requests on GitHub, then wrote docs.', facts: ['Starts evenings on GitHub before switching to Google Docs.'], persona: 'A night-time builder.' });
    case 'agent_chat': {
      await wait(900);
      const q = String(a['question']).toLowerCase();
      if (q.includes('best') || q.includes('open')) {
        return r({
          reply: "I'd like to open Best Buy in Browser 1 for you. I'm also checking the PS5 price.",
          agent: a['agent'],
          actions: [
            mockAction(501, 'navigator', 'open_url', { url: 'https://www.bestbuy.com/', browser: 1 }, 'proposed', 'You asked me to open Best Buy'),
            mockAction(502, 'navigator', 'search_web', { query: 'PS5 price Best Buy' }, 'done', 'Find the current price', '1. PlayStation 5 Console – $449.99\nbestbuy.com'),
          ],
        });
      }
      if (q.includes('screenshot')) {
        return r({ reply: 'Saved a screenshot of Browser 1 in your GENIQ folder.', agent: a['agent'], actions: [mockAction(503, 'scribe', 'screenshot', { browser: 1 }, 'done', 'You asked for a screenshot', 'Saved a screenshot of Browser 1.', mockThumb(), '~/Documents/GENIQ/admin/Screenshots/2026-12-03 9.41 PM Browser 1.png')] });
      }
      return r({ reply: 'Admin spends the most time on github.com: 1 h 5 min in front across 40 visits, mostly around 10 PM.', agent: a['agent'], actions: [] });
    }
    case 'greet':
      await wait(700);
      return r({ text: 'Hey admin, still up past midnight, I see. How are you holding up tonight?', byClaude: true });
    case 'voice_hands_free':
      return r(undefined);
    case 'team_chat_with_note':
    case 'team_chat': {
      await wait(1100);
      const q = String(a['question']).toLowerCase();
      if (q.includes('best') || q.includes('open') || q.includes('price')) {
        return r({
          reply: 'Best Buy has the PS5 at $449.99. I can open it in Browser 1 for you; just say yes below.',
          steps: [
            {
              agent: 'navigator', agentName: 'Navigator', task: 'Find the current PS5 price on bestbuy.com and offer to open the page.',
              reply: 'Best Buy has the PS5 at $449.99.',
              actions: [
                mockAction(502, 'navigator', 'search_web', { query: 'PS5 price Best Buy' }, 'done', 'Find the current price', '1. PlayStation 5 Console – $449.99\nbestbuy.com'),
                mockAction(501, 'navigator', 'open_url', { url: 'https://www.bestbuy.com/', browser: 1 }, 'proposed', 'So you can see it'),
              ],
            },
          ],
          actions: [],
        });
      }
      if (q.includes('screenshot')) {
        return r({ reply: 'Saved a screenshot of Browser 1 in your GENIQ folder.', steps: [{ agent: 'scribe', agentName: 'Scribe', task: 'Take a screenshot of Browser 1.', reply: 'Saved a screenshot of Browser 1.', actions: [mockAction(503, 'scribe', 'screenshot', { browser: 1 }, 'done', 'You asked for a screenshot', 'Saved a screenshot of Browser 1.', mockThumb(), '~/Documents/GENIQ/admin/Screenshots/shot.png')] }], actions: [] });
      }
      return r({ reply: 'You spend the most time on github.com: 1 h 5 min in front across 40 visits, mostly around 10 PM.', steps: [], actions: [] });
    }
    case 'agent_decide':
      await wait(700);
      return r({ action: { ...mockAction(a['actionId'], 'navigator', 'open_url', { url: 'https://www.bestbuy.com/', browser: 1 }, a['decision'] === 'deny' ? 'declined' : 'done', null, a['decision'] === 'deny' ? null : 'Opened https://www.bestbuy.com/ in a new tab in Browser 1.') }, reply: a['decision'] === 'deny' ? null : 'Done: Best Buy is open in Browser 1. The PS5 is $449.99 there.' });
    case 'agents_login':
      return r({
        greeting: 'I noticed you open bestbuy.com right after you log in: 10 of your last 12 logins. Want me to do that for you every time?',
        done: [],
        proposals: [mockRoutines()[0]],
        watching: [mockRoutines()[1]],
        threshold: 10,
      });
    case 'routine_decide':
      return r({ routine: { ...mockRoutines()[0], status: a['decision'] === 'always' ? 'active' : 'ready' }, action: a['decision'] === 'always' || a['decision'] === 'once' ? mockAction(504, 'navigator', 'open_url', { url: 'https://www.bestbuy.com/' }, 'done', 'Routine: you open bestbuy.com after logging in', 'Opened https://www.bestbuy.com/ in a new tab.') : null });
    case 'agents_overview':
      return r(mockAgents());
    case 'system_overview':
      return r({ profiles: 2, sessions: 14, samples: 4120, visits: 932, memories: 186, memoryKinds: [['page', 80], ['site', 34], ['session', 9], ['habit', 12], ['fact', 7]], facts: 7, routines: 3, automations: 1, actions: 12, waiting: 1, events: 120, dbBytes: 2400000, dims: 256, voiceModel: true, claudeCode: true, apiKey: false, lastAction: 'navigator · open_url' });
    case 'voice_status':
      return r({ ready: true, recording: false });
    case 'voice_stop':
      await wait(600);
      return r({ text: 'What does admin do in the morning?', seconds: 2.1 });
    case 'get_slots':
      return r(slotsOf(a['profileId']));
    case 'save_slots': {
      const list = (a['slots'] as Slot[]).sort((x, y) => x.desktop - y.desktop || x.number - y.number).map((s, i) => ({ ...s, number: i + 1 }));
      db.slots.set(a['profileId'], list);
      return r(list);
    }
    case 'open_browsers': {
      if (db.open && !a['replace']) return r({ alreadyOpen: db.open, opened: 0, total: 4, switchedDesktops: false, items: [], notes: [] });
      const s = slotsOf(a['profileId']);
      await wait(900);
      db.open = s.length;
      return r({
        alreadyOpen: 0, opened: s.length, total: s.length, switchedDesktops: true,
        items: s.map((x) => ({ number: x.number, desktop: x.desktop, landedOn: x.desktop, ok: true, note: null })), notes: [],
      });
    }
    case 'save_layout':
      return r({ saved: db.open > 0, slots: slotsOf(a['profileId']) });
    case 'list_browsers': {
      if (!db.open) return r([]);
      const titles = ['Inbox', 'Browser 2', 'GitHub', 'Sunset', 'Docs', 'Calendar'];
      return r(
        Array.from({ length: 6 }, (_, i) => ({
          number: i + 1, windowId: 100 + i, desktop: i < 2 ? 1 : i < 4 ? 2 : 3, onCurrentDesktop: i < 2,
          bounds: { x: 0, y: 0, width: 800, height: 600 }, title: titles[i], url: ['https://mail.google.com', 'file:///slot.html', 'https://github.com', 'file:///view/x.html', 'https://docs.google.com', 'https://calendar.google.com'][i],
          image: i === 3 ? 'demo' : null, tabs: 1, minimized: false,
        })),
      );
    }
    case 'apply_image': {
      await wait(500);
      const n = a['slotNumber'] ?? (a['windowId'] - 99);
      const list = slotsOf(a['profileId']).map((s) => (s.number === n ? { ...s, image: 'new', thumb: a['dataBase64'] } : s));
      db.slots.set(a['profileId'], list);
      return r({ message: `Browser ${n} now shows your image.`, slots: list });
    }
    case 'set_voice':
      db.voice = !!a['on'];
      return r(undefined);
    default:
      return r(undefined);
  }
}
