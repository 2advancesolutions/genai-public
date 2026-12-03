import { Component, OnDestroy, OnInit, computed, inject, signal } from '@angular/core';
import { api, errorText, SystemInfo } from './api';
import { Toasts } from './toasts';

type Layer = 'you' | 'core' | 'data' | 'ai' | 'ui';

interface Node {
  id: string;
  x: number;
  y: number;
  layer: Layer;
  title: string;
  icon: string;
  what: string;
  tech: string[];
  code: string;
  /** Size, when not the standard box. */
  w?: number;
  h?: number;
  /** Own color (each agent has one). */
  color?: string;
  /** A container drawn behind other boxes (GENIQ's team). */
  group?: boolean;
}

interface Edge {
  id: string;
  from: string;
  to: string;
  label: string;
  both?: boolean;
  /** Custom curve when the straight route would cross a box. */
  path?: string;
  lx?: number;
  ly?: number;
}

interface Step {
  edge: string;
  text: string;
  /** Extra boxes to light up on this step (for example the teammate doing the work). */
  also?: string[];
}

const W = 190;
const H = 76;

const LAYERS: Record<Layer, { label: string; color: string }> = {
  you: { label: 'You and your computer', color: '#d9dcff' },
  core: { label: 'GENIQ app (Rust)', color: '#338ced' },
  data: { label: 'Memory', color: '#00a888' },
  ai: { label: 'GENIQ, its team and AI', color: '#b79bff' },
  ui: { label: 'Screens', color: '#e76624' },
};

const NODES: Node[] = [
  { id: 'team', x: 955, y: 440, w: 430, h: 420, group: true, layer: 'ai', title: 'GENIQ’s team', icon: '', what: 'You only ever talk to GENIQ. Behind the scenes GENIQ is the team lead: it answers what it can, and hands the rest to a specialist. Each specialist has its own tools, learns something different, and reports back in the chat in its own voice.', tech: ['Supervisor + 4 specialists', 'LangGraph lead graph', 'Approvals by security level'], code: 'src-tauri/src/agents.rs · brain/src/graphs.ts' },
  { id: 'you', x: 110, y: 100, layer: 'you', title: 'You', icon: 'M12 12a4 4 0 1 0 0-8 4 4 0 0 0 0 8zM4 21a8 8 0 0 1 16 0', what: 'Each person has a profile with a security level. Picking a profile is a login: it starts a session and opens that person’s browsers. Nothing talks or pops up until you open the chat.', tech: ['Profiles', 'Sessions', 'Security levels 1–3'], code: 'src-tauri/src/db.rs' },
  { id: 'chrome', x: 110, y: 270, layer: 'you', title: 'Chrome browsers', icon: 'M3 6h18v13H3zM3 10h18M7 8h.01M10 8h.01', what: 'Every profile gets its own Chrome with its own logins and history. GENIQ drives it over the Chrome DevTools Protocol: open windows, place them, read pages, take screenshots.', tech: ['Google Chrome', 'DevTools Protocol', 'WebSocket'], code: 'src-tauri/src/chrome.rs' },
  { id: 'control', x: 110, y: 440, layer: 'core', title: 'Desktops & windows', icon: 'M3 5h8v6H3zM13 5h8v6h-8zM3 13h8v6H3zM13 13h8v6h-8z', what: 'Restores each browser to its desktop and spot. On a Mac it presses the Switch to Desktop keys and reads desktops through the window server; on Windows it uses virtual desktops.', tech: ['macOS Spaces', 'Windows virtual desktops', 'Accessibility'], code: 'src-tauri/platform/' },
  { id: 'voice', x: 110, y: 700, layer: 'you', title: 'Voice', icon: 'M12 3a3 3 0 0 0-3 3v6a3 3 0 0 0 6 0V6a3 3 0 0 0-3-3zM5 11a7 7 0 0 0 14 0M12 18v3', what: 'Hands-free keeps the mic listening: when you stop talking, Whisper turns it into text on this computer and sends it. It pauses while the team is speaking so it never hears itself. Each teammate has its own voice. Audio never leaves the computer.', tech: ['whisper.cpp (base.en)', 'Voice activity detection', 'A voice per agent'], code: 'src-tauri/src/voice.rs' },
  { id: 'tracker', x: 350, y: 160, layer: 'core', title: 'Observer’s eyes', icon: 'M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12s-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z', what: 'Every 5 seconds: what each browser shows (address and title only), which window is in front, and whether the keyboard or mouse was used in the last minute.', tech: ['Rust', 'tokio', 'Window server'], code: 'src-tauri/src/track.rs' },
  { id: 'tools', x: 350, y: 510, layer: 'core', title: 'Tools', icon: 'M14.7 6.3a4 4 0 0 0-5.4 5.4L3 18l3 3 6.3-6.3a4 4 0 0 0 5.4-5.4l-2.6 2.6-2.4-2.4z', what: 'What the team can do: open pages, search and read the web, take screenshots, save notes, remember facts. Acting tools ask first (or never run) depending on the security level.', tech: ['open_url', 'search_web', 'read_page', 'screenshot', 'save_note', 'remember'], code: 'src-tauri/src/tools.rs' },
  { id: 'screens', x: 350, y: 700, layer: 'ui', title: 'Screens & chat', icon: 'M4 5h16v11H4zM8 20h8M12 16v4', what: 'The app you’re looking at: Home, Learning, this Diagram, and the chat. In the chat you talk to GENIQ; teammates join in when GENIQ brings them in, and you approve what they do.', tech: ['Angular 22', 'Tauri 2 webview', 'Signals'], code: 'src/app/' },
  { id: 'sqlite', x: 590, y: 160, layer: 'data', title: 'SQLite database', icon: 'M12 3c4.4 0 8 1.3 8 3s-3.6 3-8 3-8-1.3-8-3 3.6-3 8-3zM4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3', what: 'The single source of truth, stored on this computer: activity samples, Chrome history, sessions, events, routines and every agent action.', tech: ['SQLite (WAL)', 'rusqlite', 'activity · history · sessions · routines · actions'], code: 'src-tauri/src/db.rs' },
  { id: 'vector', x: 590, y: 370, layer: 'data', title: 'Vector memory', icon: 'M5 18l4-7 4 4 6-10M5 18h14', what: 'Short memories about each person (sites, pages, sessions, habits, Claude’s facts), each turned into 256 numbers with a local hashing embedding. Similar memories get similar numbers: that powers the map and what GENIQ recalls when you talk.', tech: ['256-d hashing embedding', 'Cosine similarity', 'PCA + k-means'], code: 'src-tauri/src/learn.rs' },
  { id: 'learning', x: 955, y: 140, layer: 'data', title: 'Learning engine', icon: 'M4 19h16M6 16l3-5 3 3 3-6 3 4', what: 'Counts habits (after A comes B), ranks login routines (k-ranking, top 5), grades its own predictions by replaying history, and scores how ready each person is to have an agent act for them.', tech: ['Markov habits', 'k-ranking', 'Replay accuracy', 'Readiness'], code: 'src-tauri/src/learn.rs · routines.rs' },
  { id: 'geniq', x: 860, y: 460, layer: 'ai', color: '#7c8cff', title: 'GENIQ', icon: 'M12 3.5l1.9 4.9 4.9 1.9-4.9 1.9L12 17.1l-1.9-4.9-4.9-1.9 4.9-1.9z', what: 'The one you talk to. It greets you like a person when you open the chat, answers from your data and memories, and when a job needs a specialist it hands it off, follows up, and sums up what the team found.', tech: ['Team lead (supervisor)', 'Keeps the conversation', 'Voice: Samantha'], code: 'agents.rs team_chat · graphs.ts leadGraph' },
  { id: 'observer', x: 1075, y: 320, w: 170, h: 56, layer: 'ai', color: '#00a888', title: 'Observer', icon: 'M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12s-3.5 6.5-9.5 6.5S2.5 12 2.5 12zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z', what: 'Watches for routines. When something you do after logging in reaches the threshold (3, 5 or 10 logins), it asks in the chat whether it should be done for you every time.', tech: ['k-ranked routines', 'Login window 15 min', 'Voice: Moira'], code: 'src-tauri/src/routines.rs' },
  { id: 'navigator', x: 1075, y: 415, w: 170, h: 56, layer: 'ai', color: '#338ced', title: 'Navigator', icon: 'M12 3a9 9 0 1 0 0 18 9 9 0 0 0 0-18zM15.5 8.5l-2 5-5 2 2-5z', what: 'Does things in your browsers: opens sites, searches the web, reads pages and takes screenshots. Runs the routines you approved at every login.', tech: ['open_url', 'search_web', 'read_page', 'screenshot', 'Voice: Daniel'], code: 'src-tauri/src/tools.rs' },
  { id: 'scribe', x: 1075, y: 510, w: 170, h: 56, layer: 'ai', color: '#e76624', title: 'Scribe', icon: 'M4 20h4L19 9l-4-4L4 16zM14 6l4 4', what: 'Writes things down: saves notes and files to your GENIQ folder, and remembers facts you tell it.', tech: ['save_note', 'remember', 'Voice: Karen'], code: 'src-tauri/src/tools.rs' },
  { id: 'analyst', x: 1075, y: 605, w: 170, h: 56, layer: 'ai', color: '#b79bff', title: 'Analyst', icon: 'M5 19V11M10 19V5M15 19v-6M20 19V9', what: 'Studies your patterns: where time goes, habits and predictions. After each session it reflects with Claude and turns what it learned into memories.', tech: ['Reflection', 'Persona', 'Voice: Tessa'], code: 'src-tauri/src/learn.rs' },
  { id: 'brain', x: 1295, y: 300, layer: 'ai', title: 'Brain (LangGraph)', icon: 'M9 4a3 3 0 0 0-3 3 3 3 0 0 0-2 5 3 3 0 0 0 2 5 3 3 0 0 0 6 0V4.5A3 3 0 0 0 9 4zM15 4a3 3 0 0 1 3 3 3 3 0 0 1 2 5 3 3 0 0 1-2 5 3 3 0 0 1-6 0', what: 'A TypeScript helper next to the app. LangGraph flows: lead (GENIQ decides: answer or hand off), agent (a specialist plans with its tools), greet (a personal hello), reflect (facts and persona after a session).', tech: ['TypeScript', 'LangGraph', 'bun'], code: 'brain/src/graphs.ts' },
  { id: 'claude', x: 1295, y: 540, layer: 'ai', title: 'Claude Opus 5.5', icon: 'M12 3l2.2 6.8H21l-5.5 4 2.1 6.7L12 16.4l-5.6 4.1 2.1-6.7-5.5-4h6.8z', what: 'The model that thinks for the whole team. Reached through your Claude login (Claude Code) or an Anthropic API key kept in the system keychain.', tech: ['claude-opus-5-5', 'Claude Code', 'Anthropic SDK'], code: 'brain/src/llm.ts' },
];

const EDGES: Edge[] = [
  { id: 'you-chrome', from: 'you', to: 'chrome', label: 'you browse' },
  { id: 'control-chrome', from: 'control', to: 'chrome', label: 'restore across desktops' },
  { id: 'chrome-tracker', from: 'chrome', to: 'tracker', label: 'every 5 s', path: 'M205 262 C 230 262, 230 168, 255 168', lx: 236, ly: 216 },
  { id: 'chrome-sqlite', from: 'chrome', to: 'sqlite', label: 'Chrome history', path: 'M205 282 C 400 300, 430 210, 495 182', lx: 420, ly: 262 },
  { id: 'tracker-sqlite', from: 'tracker', to: 'sqlite', label: 'samples', lx: 470, ly: 150 },
  { id: 'sqlite-vector', from: 'sqlite', to: 'vector', label: 'text → vectors' },
  { id: 'sqlite-learning', from: 'sqlite', to: 'learning', label: 'habits · routines', lx: 772, ly: 134 },
  { id: 'learning-observer', from: 'learning', to: 'observer', label: 'ranked routines', path: 'M1010 178 C 1010 240, 1075 240, 1075 292', lx: 1112, ly: 250 },
  { id: 'vector-geniq', from: 'vector', to: 'geniq', label: 'memories', path: 'M685 380 C 725 380, 730 460, 765 460', lx: 712, ly: 446 },
  { id: 'screens-geniq', from: 'screens', to: 'geniq', label: 'you talk to GENIQ', both: true, path: 'M445 700 C 640 700, 700 478, 765 474', lx: 600, ly: 676 },
  { id: 'geniq-observer', from: 'geniq', to: 'observer', label: '', both: true, path: 'M955 446 C 972 446, 972 320, 990 320' },
  { id: 'geniq-navigator', from: 'geniq', to: 'navigator', label: '', both: true, path: 'M955 454 C 972 454, 972 415, 990 415' },
  { id: 'geniq-scribe', from: 'geniq', to: 'scribe', label: '', both: true, path: 'M955 466 C 972 466, 972 510, 990 510' },
  { id: 'geniq-analyst', from: 'geniq', to: 'analyst', label: '', both: true, path: 'M955 474 C 972 474, 972 605, 990 605' },
  { id: 'team-brain', from: 'team', to: 'brain', label: 'the team thinks here', both: true, path: 'M1170 330 C 1185 330, 1185 310, 1200 310', lx: 1295, ly: 358 },
  { id: 'brain-claude', from: 'brain', to: 'claude', label: 'Claude Opus', both: true, lx: 1300, ly: 430 },
  { id: 'brain-vector', from: 'brain', to: 'vector', label: 'reflect → facts', path: 'M1295 262 C 1295 150, 720 150, 665 332', lx: 812, ly: 208 },
  { id: 'team-tools', from: 'team', to: 'tools', label: 'approved actions', path: 'M740 590 C 620 590, 560 520, 445 516', lx: 600, ly: 584 },
  { id: 'tools-chrome', from: 'tools', to: 'chrome', label: 'open · search · read', path: 'M255 490 C 225 450, 235 340, 205 292', lx: 262, ly: 392 },
  { id: 'voice-screens', from: 'voice', to: 'screens', label: 'speech → text', lx: 230, ly: 756 },
];

const TRACES: { key: string; label: string; steps: Step[] }[] = [
  {
    key: 'browse',
    label: 'You browse',
    steps: [
      { edge: 'you-chrome', text: 'You open sites in your profile’s own Chrome.' },
      { edge: 'chrome-tracker', text: 'Every 5 seconds GENIQ reads each browser: the site, which window is in front, and whether you’re active.' },
      { edge: 'tracker-sqlite', text: 'Each sample becomes a row in SQLite, on this computer.' },
      { edge: 'chrome-sqlite', text: 'Every 5 minutes GENIQ copies new pages from that Chrome’s history.' },
      { edge: 'sqlite-vector', text: 'Short memories about you are turned into 256-number vectors.' },
      { edge: 'sqlite-learning', text: 'Habits and login routines are counted and ranked (top 5).' },
      { edge: 'learning-observer', text: 'The Observer keeps an eye on the ranking, waiting for a routine to reach the threshold.' },
    ],
  },
  {
    key: 'login',
    label: 'You log in',
    steps: [
      { edge: 'control-chrome', text: 'GENIQ switches desktops and reopens your browsers where you left them.' },
      { edge: 'learning-observer', text: 'The Observer checks your ranked routines, like bestbuy.com on 10 of your last 12 logins.' },
      { edge: 'team-tools', text: 'Routines you already approved run quietly: the Navigator opens bestbuy.com.', also: ['navigator'] },
      { edge: 'tools-chrome', text: 'It opens in your browser and is logged. Nothing pops up or talks.' },
      { edge: 'screens-geniq', text: 'When you open the chat, GENIQ says hi and asks how you’re feeling. No summary.' },
      { edge: 'geniq-observer', text: 'Then the Observer chimes in: “You open bestbuy.com every time. Want me to do that for you?”' },
    ],
  },
  {
    key: 'ask',
    label: 'You ask',
    steps: [
      { edge: 'voice-screens', text: 'You talk (hands-free or the mic). Whisper turns it into text on this computer.' },
      { edge: 'screens-geniq', text: 'Your words go to GENIQ, your one point of contact.' },
      { edge: 'vector-geniq', text: 'GENIQ pulls in your data and closest memories.' },
      { edge: 'team-brain', text: 'GENIQ decides: answer itself, or hand the job to a teammate.', also: ['geniq'] },
      { edge: 'geniq-navigator', text: '“Find the price of a PS5”: GENIQ hands it to the Navigator.' },
      { edge: 'brain-claude', text: 'The Navigator plans its steps with Claude Opus 5.5.', also: ['navigator'] },
      { edge: 'team-tools', text: 'It searches and reads pages. Acting tools wait for your OK.', also: ['navigator'] },
      { edge: 'tools-chrome', text: 'The pages open in your Chrome.' },
      { edge: 'screens-geniq', text: 'The Navigator reports back in the chat, in its own voice.', also: ['navigator'] },
    ],
  },
  {
    key: 'learn',
    label: 'It learns',
    steps: [
      { edge: 'tracker-sqlite', text: 'A session’s record is saved: sites, times, browsers, desktops.' },
      { edge: 'geniq-analyst', text: 'After the session, the Analyst reflects on it.' },
      { edge: 'brain-claude', text: 'Claude writes a summary, lasting facts and a persona.', also: ['analyst'] },
      { edge: 'brain-vector', text: 'The facts become memories (vectors) the whole team can search.' },
      { edge: 'sqlite-learning', text: 'Habits, routines and predictions update; accuracy is re-checked.' },
      { edge: 'learning-observer', text: 'Next time, every teammate knows a little more about you.' },
    ],
  },
];

/** The Diagram tab: how GENIQ works, drawn live. */
@Component({
  selector: 'dm-diagram',
  template: `
    <div class="content diagram-page">
      <section class="learn-hero">
        <div class="grow">
          <h1>How GENIQ works</h1>
          <p class="muted">Every box is a real part of the app, with live numbers. You talk to GENIQ; GENIQ runs a team behind the scenes. Click a box, or play a trace step by step.</p>
        </div>
        <div class="traces">
          @for (t of traces; track t.key) {
            <button class="btn sm" [class.primary]="trace() === t.key" (click)="play(t.key)">▶ {{ t.label }}</button>
          }
        </div>
      </section>

      <div class="panel diagram-wrap">
        @if (caption(); as c) {
          <div class="caption"><span class="caption-n">{{ stepIndex() + 1 }}/{{ stepCount() }}</span>{{ c }}</div>
        }
        <svg viewBox="0 0 1400 780" class="diagram" role="img" aria-label="Diagram of how GENIQ works">
          <defs>
            <radialGradient id="dg-bg" cx="55%" cy="40%" r="75%">
              <stop offset="0" stop-color="#171a2e" />
              <stop offset="1" stop-color="#0b0b10" />
            </radialGradient>
            <marker id="dg-arrow" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0 0 L10 5 L0 10 z" fill="#8e95c9" />
            </marker>
            <marker id="dg-arrow-hot" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="7" markerHeight="7" orient="auto-start-reverse">
              <path d="M0 0 L10 5 L0 10 z" fill="#ffffff" />
            </marker>
          </defs>
          <rect x="0" y="0" width="1400" height="780" rx="16" fill="url(#dg-bg)" />
          @for (g of groups; track g.id) {
            <g class="dg-group" [class.sel]="selected() === g.id" [class.hot]="hotNodes().includes(g.id)" (click)="select(g.id)">
              <rect [attr.x]="g.x - g.w! / 2" [attr.y]="g.y - g.h! / 2" [attr.width]="g.w" [attr.height]="g.h" rx="22" />
              <text [attr.x]="g.x - g.w! / 2 + 18" [attr.y]="g.y - g.h! / 2 + 26" class="dg-group-title">GENIQ’S TEAM</text>
              <text [attr.x]="g.x - g.w! / 2 + 18" [attr.y]="g.y - g.h! / 2 + 44" class="dg-sub">{{ live(g.id) }}</text>
            </g>
          }
          @for (c of columns; track c.x) {
            <text [attr.x]="c.x" y="30" class="dg-col" text-anchor="middle">{{ c.label }}</text>
          }

          @for (e of edges; track e.id) {
            <g class="dg-edge" [class.hot]="hotEdge() === e.id" [class.dim]="!!trace() && hotEdge() !== e.id">
              <path [attr.d]="pathOf(e)" class="dg-line" [attr.marker-end]="hotEdge() === e.id ? 'url(#dg-arrow-hot)' : 'url(#dg-arrow)'"
                    [attr.marker-start]="e.both ? (hotEdge() === e.id ? 'url(#dg-arrow-hot)' : 'url(#dg-arrow)') : null" />
              <path [attr.d]="pathOf(e)" class="dg-flow" />
              @if (e.label) {
                <text [attr.x]="labelPos(e).x" [attr.y]="labelPos(e).y" class="dg-elabel" text-anchor="middle">{{ e.label }}</text>
              }
            </g>
          }

          @for (n of boxes; track n.id) {
            <g class="dg-node" [class.agent]="!!n.color" [class.sel]="selected() === n.id" [class.hot]="hotNodes().includes(n.id)" [class.dim]="!!trace() && !hotNodes().includes(n.id)"
               (click)="select(n.id)" [attr.transform]="'translate(' + (n.x - wOf(n) / 2) + ',' + (n.y - hOf(n) / 2) + ')'">
              <rect [attr.width]="wOf(n)" [attr.height]="hOf(n)" rx="14" class="dg-box" [attr.stroke]="colorOf(n)" />
              <rect x="0" y="12" width="4" [attr.height]="hOf(n) - 24" rx="2" [attr.fill]="colorOf(n)" />
              <circle [attr.cx]="hOf(n) < H ? 28 : 34" [attr.cy]="hOf(n) / 2" [attr.r]="hOf(n) < H ? 14 : 17" class="dg-icon-bg" [attr.fill]="colorOf(n)" />
              <g [attr.transform]="hOf(n) < H ? 'translate(18,' + (hOf(n) / 2 - 10) + ') scale(.84)' : 'translate(22,' + (hOf(n) / 2 - 12) + ')'"
                 fill="none" stroke="#0b0b10" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round">
                <path [attr.d]="n.icon" />
              </g>
              <text [attr.x]="hOf(n) < H ? 50 : 60" [attr.y]="hOf(n) / 2 - 4" class="dg-title">{{ n.title }}</text>
              <text [attr.x]="hOf(n) < H ? 50 : 60" [attr.y]="hOf(n) / 2 + 13" class="dg-sub">{{ live(n.id) }}</text>
            </g>
          }
        </svg>
      </div>

      <div class="dg-bottom">
        <section class="panel chart-card">
          @if (node(); as n) {
            <div class="row" style="gap: 10px">
              <span class="layer-dot" [style.background]="colorOf(n)"></span>
              <h2 class="grow">{{ n.title }}</h2>
              <span class="small faint">{{ layers[n.layer].label }}</span>
            </div>
            <p class="dg-what">{{ n.what }}</p>
            <div class="chips" style="margin: 10px 0">
              @for (t of n.tech; track t) { <span class="pill">{{ t }}</span> }
            </div>
            <div class="kv"><span>Live</span><b>{{ live(n.id) }}</b></div>
            <div class="kv"><span>In the code</span><b class="mono">{{ n.code }}</b></div>
          } @else {
            <h2>Click a box</h2>
            <p class="dg-what muted">Each part of GENIQ explains itself here: what it does, the technology behind it, and its live numbers.</p>
          }
        </section>
        <section class="panel chart-card">
          <h3>Layers</h3>
          @for (l of layerList; track l.key) {
            <div class="kv"><span><i class="layer-dot" [style.background]="l.color"></i>{{ l.label }}</span></div>
          }
          <h3 style="margin-top: 16px">Built with</h3>
          <div class="chips" style="margin-top: 8px">
            @for (t of stack; track t) { <span class="pill">{{ t }}</span> }
          </div>
          @if (info(); as s) {
            <p class="small faint" style="margin-top: 12px">
              Database {{ bytes(s.dbBytes) }} · {{ s.events }} events logged{{ s.lastAction ? ' · last agent action: ' + s.lastAction : '' }}
            </p>
          }
        </section>
      </div>
    </div>
  `,
})
export class Diagram implements OnInit, OnDestroy {
  private readonly toasts = inject(Toasts);
  protected readonly W = W;
  protected readonly H = H;
  protected readonly boxes = NODES.filter((n) => !n.group);
  protected readonly groups = NODES.filter((n) => n.group);
  protected readonly edges = EDGES;
  protected readonly traces = TRACES;
  protected readonly layers = LAYERS;
  protected readonly layerList = (Object.keys(LAYERS) as Layer[]).map((k) => ({ key: k, ...LAYERS[k] }));
  protected readonly columns = [
    { x: 110, label: 'YOU' },
    { x: 350, label: 'GENIQ APP' },
    { x: 590, label: 'MEMORY' },
    { x: 955, label: 'LEARNING · GENIQ & TEAM' },
    { x: 1295, label: 'AI' },
  ];
  protected readonly stack = ['Tauri 2', 'Rust', 'Angular 22', 'TypeScript', 'LangGraph', 'Claude Opus 5.5', 'whisper.cpp', 'SQLite', 'Chrome DevTools Protocol', 'bun', 'System voices'];

  protected readonly info = signal<SystemInfo | null>(null);
  protected readonly selected = signal<string | null>(null);
  protected readonly trace = signal<string | null>(null);
  protected readonly stepIndex = signal(0);
  private timer: ReturnType<typeof setInterval> | null = null;
  private refresh: ReturnType<typeof setInterval> | null = null;

  protected readonly node = computed(() => NODES.find((n) => n.id === this.selected()) ?? null);
  protected readonly steps = computed(() => TRACES.find((t) => t.key === this.trace())?.steps ?? []);
  protected readonly stepCount = computed(() => this.steps().length);
  protected readonly hotEdge = computed(() => this.steps()[this.stepIndex()]?.edge ?? null);
  protected readonly caption = computed(() => this.steps()[this.stepIndex()]?.text ?? null);
  protected readonly hotNodes = computed(() => {
    const step = this.steps()[this.stepIndex()];
    const e = EDGES.find((x) => x.id === step?.edge);
    return e ? [e.from, e.to, ...(step.also ?? [])] : [];
  });

  async ngOnInit() {
    await this.load();
    this.refresh = setInterval(() => this.load(), 15_000);
  }

  ngOnDestroy() {
    if (this.timer) clearInterval(this.timer);
    if (this.refresh) clearInterval(this.refresh);
  }

  private async load() {
    try {
      this.info.set(await api.systemOverview());
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected select(id: string) {
    this.selected.set(this.selected() === id ? null : id);
  }

  protected play(key: string) {
    if (this.timer) clearInterval(this.timer);
    if (this.trace() === key) {
      this.trace.set(null);
      return;
    }
    this.trace.set(key);
    this.stepIndex.set(0);
    this.timer = setInterval(() => {
      if (this.stepIndex() + 1 >= this.stepCount()) {
        if (this.timer) clearInterval(this.timer);
        setTimeout(() => this.trace() === key && this.trace.set(null), 2600);
        return;
      }
      this.stepIndex.update((i) => i + 1);
    }, 2600);
  }

  protected wOf(n: Node) {
    return n.w ?? W;
  }

  protected hOf(n: Node) {
    return n.h ?? H;
  }

  protected colorOf(n: Node) {
    return n.color ?? LAYERS[n.layer].color;
  }

  private pos(id: string) {
    const n = NODES.find((x) => x.id === id)!;
    return { x: n.x, y: n.y, w: this.wOf(n), h: this.hOf(n) };
  }

  protected pathOf(e: Edge): string {
    if (e.path) return e.path;
    const a = this.pos(e.from);
    const b = this.pos(e.to);
    const dx = b.x - a.x;
    const dy = b.y - a.y;
    if (Math.abs(dx) >= Math.abs(dy)) {
      const sx = a.x + Math.sign(dx) * (a.w / 2);
      const tx = b.x - Math.sign(dx) * (b.w / 2);
      const mx = (sx + tx) / 2;
      return `M${sx} ${a.y} C ${mx} ${a.y}, ${mx} ${b.y}, ${tx} ${b.y}`;
    }
    const sy = a.y + Math.sign(dy) * (a.h / 2);
    const ty = b.y - Math.sign(dy) * (b.h / 2);
    const my = (sy + ty) / 2;
    return `M${a.x} ${sy} C ${a.x} ${my}, ${b.x} ${my}, ${b.x} ${ty}`;
  }

  protected labelPos(e: Edge) {
    if (e.lx !== undefined && e.ly !== undefined) return { x: e.lx, y: e.ly };
    const a = this.pos(e.from);
    const b = this.pos(e.to);
    const horizontal = Math.abs(b.x - a.x) >= Math.abs(b.y - a.y);
    return horizontal ? { x: (a.x + b.x) / 2, y: (a.y + b.y) / 2 - 9 } : { x: (a.x + b.x) / 2 + 8, y: (a.y + b.y) / 2 + 4 };
  }

  protected live(id: string): string {
    const s = this.info();
    if (!s) return '…';
    const n = (v: number) => v.toLocaleString();
    switch (id) {
      case 'you':
        return `${s.profiles} profile${s.profiles === 1 ? '' : 's'} · ${n(s.sessions)} sessions`;
      case 'chrome':
        return 'one per profile';
      case 'control':
        return 'Spaces · virtual desktops';
      case 'voice':
        return s.voiceModel ? 'Whisper ready, offline' : 'Whisper: one-time download';
      case 'tracker':
        return `${n(s.samples)} samples`;
      case 'tools':
        return `${n(s.actions)} done · ${s.waiting} waiting`;
      case 'screens':
        return 'Home · Learning · Diagram · Chat';
      case 'sqlite':
        return `${n(s.visits)} pages · ${this.bytes(s.dbBytes)}`;
      case 'vector':
        return `${n(s.memories)} memories × ${s.dims}`;
      case 'learning':
        return `${s.routines} routines · ${s.automations} automated`;
      case 'team':
        return `You talk to GENIQ. It brings in the rest.`;
      case 'geniq':
        return 'talks with you · leads';
      case 'observer':
        return `${s.routines} routines found`;
      case 'navigator':
        return `${s.automations} run at login`;
      case 'scribe':
        return 'notes · files';
      case 'analyst':
        return `${n(s.facts)} facts learned`;
      case 'brain':
        return 'lead · agent · greet';
      case 'claude':
        return s.apiKey ? 'via API key' : s.claudeCode ? 'via your Claude login' : 'not connected';
      default:
        return '';
    }
  }

  protected bytes(b: number) {
    if (b < 1e6) return `${Math.round(b / 1e3)} KB`;
    return `${(b / 1e6).toFixed(1)} MB`;
  }
}
