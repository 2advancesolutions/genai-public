import { Component, ElementRef, HostListener, OnDestroy, effect, inject, input, signal, untracked, viewChild } from '@angular/core';
import { ActionView, api, BrainStatus, errorText, on, Profile, Routine, TeamProgress } from './api';
import { ActionCard, AGENT_NAMES, AgentAvatar, ChatBus } from './agent-ui';
import { Toasts } from './toasts';

interface Msg {
  role: 'you' | 'agent' | 'note' | 'handoff';
  agent?: string;
  text: string;
  voice?: boolean;
  actions?: ActionView[];
  routine?: Routine;
  routineDone?: boolean;
}

const TEAM = ['observer', 'navigator', 'scribe', 'analyst'];

/** The chat: you talk to GENIQ, and GENIQ's team (Observer, Navigator, Scribe, Analyst) joins in. */
@Component({
  selector: 'dm-chat',
  imports: [AgentAvatar, ActionCard],
  template: `
    @if (!open()) {
      <button class="ask-fab" [class.listening]="handsFree()" (click)="show()" [title]="handsFree() ? 'GENIQ is listening' : 'Ask GENIQ (⌘K)'">
        <dm-agent id="geniq" [size]="26" [live]="true" />
        <span>{{ handsFree() ? 'Listening…' : 'Ask GENIQ' }}</span>
        @if (unread()) { <i class="unread"></i> }
      </button>
    } @else {
      <aside class="chat" role="dialog" aria-label="Ask GENIQ">
        <header class="chat-head">
          <dm-agent id="geniq" [size]="32" [live]="busy() || hearing()" />
          <div class="grow">
            <div style="font-weight: 700">GENIQ <span class="team-word">& team</span></div>
            <button class="engine" (click)="showKey.set(!showKey())" [title]="status()?.engine === 'anthropic-api' ? 'Using your API key' : 'Using your Claude login'">
              <i [class.ok]="status()?.ok"></i>
              {{ status() ? (status()!.ok ? 'Claude Opus 5.5' : 'Claude not connected') : 'Connecting…' }}
            </button>
          </div>
          <div class="team" title="GENIQ's team. GENIQ brings them in when they're needed.">
            @for (id of team; track id) {
              <span class="team-member" [class.on]="working() === id" [title]="names[id]"><dm-agent [id]="id" [size]="20" [live]="working() === id" /></span>
            }
          </div>
          <button class="btn ghost sm" (click)="clear()" title="New conversation">New</button>
          <button class="btn ghost sm" (click)="open.set(false)" aria-label="Close">✕</button>
        </header>

        @if (showKey()) {
          <div class="keybox">
            <p class="small muted">
              {{ status()?.detail }}.
              @if (status()?.claudeCode) { Claude Code is installed, so no key is needed. } Optionally use an Anthropic API key instead. It's stored in your system keychain.
            </p>
            <div class="row">
              <input class="input" type="password" placeholder="sk-ant-…" [value]="key()" (input)="key.set($any($event.target).value)" />
              <button class="btn sm" (click)="saveKey()">Save</button>
            </div>
            @if (status()?.hasApiKey) {
              <button class="btn ghost sm danger" (click)="removeKey()">Remove saved key</button>
            }
          </div>
        }

        <div class="hands-free-bar" [class.on]="handsFree()">
          <button class="switch" [class.on]="handsFree()" (click)="toggleHandsFree()" role="switch" [attr.aria-checked]="handsFree()">
            <i></i>
          </button>
          <div class="grow">
            <b>Hands-free</b>
            <span class="small muted">
              {{ handsFree() ? voiceStateText() : 'Keep listening in the background: just talk, and GENIQ answers out loud.' }}
            </span>
          </div>
          @if (profiles().length > 1) {
            <select class="select sm" [value]="scope() ?? ''" (change)="setScope($any($event.target).value)" title="Who the questions are about">
              <option value="">About everyone</option>
              @for (p of profiles(); track p.id) {
                <option [value]="p.id">About {{ p.name }}</option>
              }
            </select>
          }
        </div>

        <div class="chat-log" #log>
          @for (m of messages(); track $index) {
            @switch (m.role) {
              @case ('agent') {
                <div class="msg-agent">
                  <dm-agent [id]="m.agent ?? 'geniq'" [size]="24" />
                  <div class="grow">
                    <div class="msg-from" [style.color]="color(m.agent)">{{ names[m.agent ?? 'geniq'] }}</div>
                    @if (m.text) { <div class="msg claude">{{ m.text }}</div> }
                    @for (a of m.actions ?? []; track a.id) {
                      <dm-action [action]="a" (decided)="afterDecide($event, m.agent ?? 'geniq')" />
                    }
                    @if (m.routine && !m.routineDone) {
                      <div class="row routine-ask">
                        <button class="btn primary sm" (click)="routine(m, 'always')">Yes, every time</button>
                        <button class="btn sm" (click)="routine(m, 'once')">Just this time</button>
                        <button class="btn ghost sm" (click)="routine(m, 'later')">Not now</button>
                        <button class="btn ghost sm danger" (click)="routine(m, 'never')">Never</button>
                      </div>
                    }
                  </div>
                </div>
              }
              @case ('handoff') {
                <div class="handoff">
                  <dm-agent id="geniq" [size]="16" /><span class="arrow">→</span><dm-agent [id]="m.agent ?? 'geniq'" [size]="16" />
                  <span>{{ m.text }}</span>
                </div>
              }
              @default {
                <div class="msg" [class.you]="m.role === 'you'" [class.note]="m.role === 'note'">
                  @if (m.voice) { <span class="msg-voice">🎙</span> }{{ m.text }}
                </div>
              }
            }
          } @empty {
            <div class="chat-empty">
              <dm-agent id="geniq" [size]="48" [live]="true" />
              <p>Hi! I'm GENIQ. Talk to me about anything, or ask me to do something. My team jumps in when it's needed.</p>
            </div>
          }
          @if (busy()) {
            <div class="msg-agent">
              <dm-agent [id]="working() ?? 'geniq'" [size]="24" [live]="true" />
              <div class="working-line">
                <span class="dots"><span></span><span></span><span></span></span>
                {{ now() || 'GENIQ is thinking' }}…
              </div>
            </div>
          }
        </div>

        @if (messages().length === 0) {
          <div class="suggest">
            @for (s of suggestions; track s) {
              <button class="pill" (click)="send(s)">{{ s }}</button>
            }
          </div>
        }

        @if (downloading(); as d) {
          <div class="voice-dl">
            <span class="small">Getting the voice model ready (one time): {{ (d.received / 1e6).toFixed(0) }} of {{ (d.total / 1e6).toFixed(0) }} MB</span>
            <div class="bar"><i [style.width.%]="(100 * d.received) / d.total"></i></div>
          </div>
        }

        <div class="chat-input">
          <textarea
            rows="1"
            [value]="draft()"
            (input)="draft.set($any($event.target).value)"
            (keydown.enter)="enter($event)"
            [placeholder]="listening() ? 'Listening… press the mic again to send' : handsFree() ? 'Just talk, or type here…' : 'Talk to GENIQ…'"
          ></textarea>
          <button
            class="mic"
            [class.on]="listening()"
            [disabled]="transcribing() || downloading() !== null || handsFree()"
            (click)="mic()"
            [title]="handsFree() ? 'Hands-free is on' : listening() ? 'Stop and send' : 'Press, talk, press again'"
            aria-label="Talk"
          >
            @if (transcribing()) { <span class="spinner"></span> } @else {
              <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round">
                <rect x="9" y="3" width="6" height="11" rx="3" /><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5V21" />
              </svg>
            }
          </button>
          <button class="btn primary sm send" [disabled]="busy() || !draft().trim()" (click)="send()">Send</button>
        </div>
      </aside>
    }
  `,
})
export class Chat implements OnDestroy {
  /** Speak replies out loud (follows the app's voice setting). */
  readonly speakAnswers = input(true);
  private readonly toasts = inject(Toasts);
  private readonly bus = inject(ChatBus);
  private readonly log = viewChild<ElementRef<HTMLElement>>('log');

  protected readonly team = TEAM;
  protected readonly names = AGENT_NAMES;
  protected readonly suggestions = [
    'What do I spend the most time on?',
    'Where did I leave off last time?',
    'Find the price of a PS5 at Best Buy',
    'Take a screenshot of Browser 1',
    'What routines have you noticed?',
  ];
  protected readonly open = signal(false);
  protected readonly unread = signal(false);
  protected readonly messages = signal<Msg[]>([]);
  protected readonly draft = signal('');
  protected readonly scope = signal<number | null>(null);
  protected readonly profiles = signal<Profile[]>([]);
  protected readonly status = signal<BrainStatus | null>(null);
  protected readonly busy = signal(false);
  protected readonly working = signal<string | null>(null);
  protected readonly now = signal('');
  protected readonly listening = signal(false);
  protected readonly transcribing = signal(false);
  protected readonly handsFree = signal(false);
  protected readonly hearing = signal(false);
  protected readonly voiceState = signal('off');
  protected readonly downloading = signal<{ received: number; total: number } | null>(null);
  protected readonly showKey = signal(false);
  protected readonly key = signal('');
  private thread = 'chat-' + Date.now();
  /** Context for GENIQ's first answer after the login greeting. */
  private loginNote: string | null = null;
  private briefed = false;
  /** GENIQ has said hello; teammates may speak after this. */
  private readonly greeted = signal(false);
  private stopTimer: ReturnType<typeof setTimeout> | null = null;
  private unlisten: (() => void)[] = [];

  constructor() {
    effect(() => {
      if (this.bus.request()) this.show();
    });
    // A login with the chat open (or opened later): GENIQ says hello. Never while it's closed.
    effect(() => {
      const l = this.bus.login();
      if (this.open() && l && !l.delivered) untracked(() => this.greet());
    });
    // The login briefing can arrive after the greeting (browsers open first): post it then.
    effect(() => {
      const l = this.bus.login();
      if (this.greeted() && l?.briefing && !this.briefed) this.postBriefing();
    });
    this.listen();
  }

  private async listen() {
    this.unlisten.push(
      await on<{ received: number; total: number }>('voice-progress', (p) => this.downloading.set(p)),
      await on<TeamProgress>('team-progress', (p) => {
        if (!this.busy() || !p.thread.startsWith(this.thread) || p.stage === 'done') return;
        if (p.stage === 'delegate') {
          this.messages.update((m) => [...m, { role: 'handoff', agent: p.agent, text: p.text.replace(/^GENIQ asked the /, '').replace(/^(\w+) to /, '$1, please ') }]);
          this.scrollDown();
        }
        this.working.set(p.agent === 'geniq' ? null : p.agent);
        this.now.set(p.text);
      }),
      await on<{ state: string }>('voice-state', (s) => {
        this.voiceState.set(s.state);
        this.hearing.set(s.state === 'hearing');
      }),
      await on<{ text: string }>('voice-heard', (v) => this.heard(v.text)),
    );
  }

  @HostListener('document:keydown', ['$event'])
  protected keys(e: KeyboardEvent) {
    if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k') {
      e.preventDefault();
      this.open() ? this.open.set(false) : this.show();
    }
    if (e.key === 'Escape' && this.open() && !this.listening()) this.open.set(false);
  }

  async show() {
    this.open.set(true);
    this.unread.set(false);
    try {
      this.profiles.set(await api.profiles());
    } catch {
      /* keep going */
    }
    api.brainStatus().then((s) => this.status.set(s)).catch(() => {});
  }

  ngOnDestroy() {
    this.unlisten.forEach((u) => u());
    if (this.listening()) api.voiceStop().catch(() => {});
    if (this.handsFree()) api.voiceHandsFree(false).catch(() => {});
  }

  protected color(agent?: string) {
    return ({ geniq: '#a9b4ff', observer: '#5fe0c0', navigator: '#7fb6ff', scribe: '#ffa06b', analyst: '#cdb8ff' } as Record<string, string>)[agent ?? 'geniq'];
  }

  protected voiceStateText() {
    return ({ listening: 'Listening… just talk.', hearing: 'Hearing you…', thinking: 'Understanding what you said…', off: 'Starting…' } as Record<string, string>)[this.voiceState()] ?? 'Listening…';
  }

  protected setScope(v: string) {
    this.scope.set(v ? Number(v) : null);
  }

  protected clear() {
    this.messages.set([]);
    this.thread = 'chat-' + Date.now();
    this.loginNote = null;
  }

  protected enter(e: Event) {
    const k = e as KeyboardEvent;
    if (k.shiftKey) return;
    k.preventDefault();
    this.send();
  }

  private say(text: string, agent = 'geniq', queue = false) {
    if (this.speakAnswers() && text.trim()) api.speak(text, agent, queue);
  }

  private post(m: Msg) {
    this.messages.update((list) => [...list, m]);
    if (!this.open()) this.unread.set(true);
    this.scrollDown();
  }

  // ---------- the login greeting ----------

  /** Like a person: hello and how are you. No summary; the team chimes in with anything to decide. */
  private async greet() {
    const l = this.bus.login();
    if (!l || l.delivered) return;
    this.bus.login.set({ ...l, delivered: true });
    this.greeted.set(false);
    this.briefed = false;
    this.busy.set(true);
    this.now.set('GENIQ is saying hi');
    let text = '';
    try {
      text = (await api.greet(l.profileId)).text;
    } catch {
      text = `Hi ${l.name}! Good to see you. How are you feeling today?`;
    } finally {
      this.busy.set(false);
    }
    this.post({ role: 'agent', agent: 'geniq', text });
    this.say(text, 'geniq');
    this.greeted.set(true);
    if (l.recap) {
      this.loginNote =
        `The person just logged in. You greeted them and asked how they're feeling; their next message is probably the answer. ` +
        `Reply warmly and personally to that first, like a friend would. Then, only if it fits naturally, offer once to pick up where they left off. ` +
        `Where they left off: ${l.recap.text}`;
    }
  }

  /** Teammates speak up after GENIQ's hello: what they did, and routines to decide on. */
  private postBriefing() {
    const b = this.bus.login()?.briefing;
    if (!b || this.briefed) return;
    this.briefed = true;
    const opened = b.done.filter((a) => a.status === 'done');
    if (opened.length) {
      const sites = opened.map((a) => String(a.args['url'] ?? '').replace(/^https?:\/\/(www\.)?/, '').replace(/\/.*$/, ''));
      const t = `I opened ${sites.join(' and ')} for you, like every time you log in.`;
      this.post({ role: 'agent', agent: 'navigator', text: t });
      this.say(t, 'navigator', true);
    }
    for (const p of b.proposals) {
      const t = `Hi, Observer here. I noticed you open ${p.key} right after you log in: ${p.support} of your last ${p.sessions} logins. Want me to take care of that for you every time?`;
      this.post({ role: 'agent', agent: 'observer', text: t, routine: p });
      this.say(t, 'observer', true);
    }
  }

  protected async routine(m: Msg, d: 'always' | 'once' | 'later' | 'never') {
    if (!m.routine) return;
    try {
      const res = await api.routineDecide(m.routine.id, d);
      this.messages.update((list) => list.map((x) => (x === m ? { ...x, routineDone: true } : x)));
      const site = m.routine.key;
      const t =
        d === 'always'
          ? `Done. From now on I'll open ${site} for you every time you log in.`
          : d === 'once'
            ? `Opened ${site} for you. I'll ask again next time.`
            : d === 'later'
              ? "No problem, I'll ask another day."
              : `Got it. I won't bring up ${site} again.`;
      this.post({ role: 'agent', agent: d === 'always' || d === 'once' ? 'navigator' : 'observer', text: t, actions: res.action ? [res.action] : undefined });
      this.say(t, d === 'always' || d === 'once' ? 'navigator' : 'observer');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  // ---------- talking ----------

  async send(text?: string, voice = false) {
    const q = (text ?? this.draft()).trim();
    if (!q || this.busy()) return;
    this.draft.set('');
    this.post({ role: 'you', text: q, voice });
    this.busy.set(true);
    this.working.set(null);
    this.now.set('');
    const note = this.loginNote;
    this.loginNote = null;
    try {
      const r = await api.teamChatWithNote(q, this.scope(), this.thread, note);
      if (r.steps.length === 0) {
        this.post({ role: 'agent', agent: 'geniq', text: r.reply });
        this.say(r.reply, 'geniq');
      } else {
        // Each teammate reports in its own words (and voice); GENIQ sums up when several helped.
        for (const s of r.steps) {
          this.post({ role: 'agent', agent: s.agent, text: s.reply, actions: s.actions });
        }
        if (r.steps.length === 1) {
          this.say(r.steps[0].reply, r.steps[0].agent);
        } else {
          this.post({ role: 'agent', agent: 'geniq', text: r.reply });
          this.say(r.reply, 'geniq');
        }
      }
    } catch (e) {
      this.post({ role: 'note', text: errorText(e) });
    } finally {
      this.busy.set(false);
      this.working.set(null);
    }
  }

  protected afterDecide(r: { action: ActionView; reply: string | null }, agent: string) {
    if (r.reply) {
      this.post({ role: 'agent', agent, text: r.reply });
      this.say(r.reply, agent);
    }
  }

  /** Hands-free heard a sentence. Opens the chat if it was closed. */
  private heard(text: string) {
    if (!this.open()) this.show();
    if (this.busy()) {
      this.post({ role: 'note', text: `Still working on your last question. (I heard: “${text}”)` });
      return;
    }
    this.send(text, true);
  }

  protected async toggleHandsFree() {
    const next = !this.handsFree();
    try {
      if (next) {
        const v = await api.voiceStatus();
        if (!v.ready) {
          this.downloading.set({ received: 0, total: 148_000_000 });
          await api.voicePrepare();
          this.downloading.set(null);
        }
      }
      await api.voiceHandsFree(next);
      this.handsFree.set(next);
      this.toasts.show(next ? 'Hands-free is on. Just talk; GENIQ answers out loud.' : 'Hands-free is off.');
    } catch (e) {
      this.downloading.set(null);
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async mic() {
    if (this.listening()) return this.stopListening();
    try {
      const v = await api.voiceStatus();
      if (!v.ready) {
        this.downloading.set({ received: 0, total: 148_000_000 });
        await api.voicePrepare();
        this.downloading.set(null);
        this.toasts.show('Voice is ready. Press the microphone and talk.', 'ok');
        return;
      }
      api.stopSpeaking();
      await api.voiceStart();
      this.listening.set(true);
      this.stopTimer = setTimeout(() => this.stopListening(), 40_000);
    } catch (e) {
      this.downloading.set(null);
      this.toasts.show(errorText(e), 'bad');
    }
  }

  private async stopListening() {
    if (this.stopTimer) clearTimeout(this.stopTimer);
    this.stopTimer = null;
    this.listening.set(false);
    this.transcribing.set(true);
    try {
      const r = await api.voiceStop();
      if (!r.text.trim()) {
        this.toasts.show("I didn't catch that. Try again a little closer to the mic.");
        return;
      }
      await this.send(r.text, true);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    } finally {
      this.transcribing.set(false);
    }
  }

  protected async saveKey() {
    try {
      this.status.set(await api.setApiKey(this.key()));
      this.key.set('');
      this.toasts.show('Saved in your keychain.', 'ok');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async removeKey() {
    try {
      this.status.set(await api.setApiKey(null));
      this.toasts.show('Removed the saved key.');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  private scrollDown() {
    setTimeout(() => {
      const el = this.log()?.nativeElement;
      if (el) el.scrollTop = el.scrollHeight;
    }, 30);
  }
}
