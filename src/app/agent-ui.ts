import { Component, Injectable, computed, inject, input, output, signal } from '@angular/core';
import { ActionView, api, Briefing, errorText, Recap } from './api';
import { Toasts } from './toasts';

/** What happened at login, kept for the chat. Nothing is shown or said until the chat opens. */
export interface LoginPacket {
  profileId: number;
  name: string;
  recap: Recap | null;
  briefing: Briefing | null;
  delivered: boolean;
}

export const AGENT_COLORS: Record<string, string> = {
  geniq: '#7c8cff',
  observer: '#00a888',
  navigator: '#338ced',
  scribe: '#e76624',
  analyst: '#b79bff',
};

export const AGENT_NAMES: Record<string, string> = {
  geniq: 'GENIQ',
  observer: 'Observer',
  navigator: 'Navigator',
  scribe: 'Scribe',
  analyst: 'Analyst',
};

export const AGENT_IDS = ['geniq', 'observer', 'navigator', 'scribe', 'analyst'];

/** Lets any screen open the chat, and hands the chat what happened at login. */
@Injectable({ providedIn: 'root' })
export class ChatBus {
  readonly request = signal<{ agent: string; at: number } | null>(null);
  readonly login = signal<LoginPacket | null>(null);
  open(agent = 'geniq') {
    this.request.set({ agent, at: Date.now() });
  }
  startLogin(profileId: number, name: string, recap: Recap | null) {
    this.login.set({ profileId, name, recap, briefing: null, delivered: false });
  }
  addBriefing(profileId: number, briefing: Briefing) {
    const l = this.login();
    if (l && l.profileId === profileId) this.login.set({ ...l, briefing });
  }
}

/** An agent's face: a glowing orb in its color with its symbol. `live` makes it breathe. */
@Component({
  selector: 'dm-agent',
  template: `
    <span class="agent-orb" [class.live]="live()" [style.--c]="color()" [style.width.px]="size()" [style.height.px]="size()">
      <svg [attr.width]="size() * 0.52" [attr.height]="size() * 0.52" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
        @switch (id()) {
          @case ('observer') {
            <path d="M2.5 12s3.5-6.5 9.5-6.5S21.5 12 21.5 12s-3.5 6.5-9.5 6.5S2.5 12 2.5 12z" /><circle cx="12" cy="12" r="3" />
          }
          @case ('navigator') {
            <circle cx="12" cy="12" r="9" /><path d="M15.6 8.4l-2.1 5.1-5.1 2.1 2.1-5.1z" />
          }
          @case ('scribe') {
            <path d="M4 20l4.2-1L18.5 8.7a2.1 2.1 0 0 0-3-3L5.2 16 4 20z" /><path d="M13.8 7.2l3 3" />
          }
          @case ('analyst') {
            <path d="M4 20V11M10 20V5M16 20v-6M21 20H3" />
          }
          @default {
            <path d="M12 3.5l1.9 4.9 4.9 1.9-4.9 1.9L12 17.1l-1.9-4.9-4.9-1.9 4.9-1.9z" /><path d="M18.5 15.5l.8 2 2 .8-2 .8-.8 2-.8-2-2-.8 2-.8z" />
          }
        }
      </svg>
    </span>
  `,
  styles: [':host { display: inline-flex; flex: none; }'],
})
export class AgentAvatar {
  readonly id = input('geniq');
  readonly size = input(36);
  readonly live = input(false);
  protected readonly color = computed(() => AGENT_COLORS[this.id()] ?? '#7c8cff');
}

export function describeAction(a: ActionView): string {
  const g = (k: string) => (a.args?.[k] ?? '') as string;
  const b = a.args?.['browser'] ? ` in Browser ${a.args['browser']}` : '';
  switch (a.tool) {
    case 'open_url':
      return `Open ${g('url')}${b}`;
    case 'search_web':
      return `Search the web for “${g('query')}”`;
    case 'read_page':
      return a.args?.['url'] ? `Read ${g('url')}` : `Read the page in Browser ${a.args?.['browser'] ?? 1}`;
    case 'open_browsers':
      return 'Open your saved browsers';
    case 'screenshot':
      return a.args?.['screen'] ? 'Take a screenshot of the screen' : `Take a screenshot of Browser ${a.args?.['browser'] ?? 1}`;
    case 'save_note':
      return `Save the note “${g('title')}”`;
    case 'list_files':
      return 'List your GENIQ files';
    case 'remember':
      return `Remember: ${g('fact')}`;
    default:
      return a.tool;
  }
}

/** One thing an agent did or wants to do, with Allow / Always / Deny when it's waiting. */
@Component({
  selector: 'dm-action',
  imports: [AgentAvatar],
  template: `
    <div class="action" [class.waiting]="a().status === 'proposed'" [class.failed]="a().status === 'failed'">
      <div class="action-top">
        <dm-agent [id]="a().agent" [size]="24" />
        <div class="grow">
          <div class="action-title">{{ title() }}</div>
          @if (a().why) { <div class="action-why">{{ a().why }}</div> }
        </div>
        <span class="status-chip" [attr.data-s]="a().status">{{ label() }}</span>
      </div>
      @if (a().status === 'proposed') {
        <div class="action-buttons">
          <button class="btn primary sm" [disabled]="busy()" (click)="decide('allow')">
            @if (busy()) { <span class="spinner"></span> } Allow
          </button>
          @if (a().canAlways) {
            <button class="btn sm" [disabled]="busy()" (click)="decide('always')">Always allow</button>
          }
          <button class="btn ghost sm" [disabled]="busy()" (click)="decide('deny')">Deny</button>
        </div>
      }
      @if (a().result && a().status !== 'proposed') {
        <div class="action-result">{{ short(a().result!) }}</div>
      }
      @if (a().image) {
        <img class="action-img" [src]="a().image" alt="Screenshot" (click)="reveal()" />
      }
      @if (a().path) {
        <button class="btn ghost sm" style="padding-left: 0" (click)="reveal()">Show in {{ finder }}</button>
      }
    </div>
  `,
})
export class ActionCard {
  readonly action = input.required<ActionView>();
  readonly decided = output<{ action: ActionView; reply: string | null }>();
  private readonly toasts = inject(Toasts);
  protected readonly busy = signal(false);
  private readonly override = signal<ActionView | null>(null);
  protected readonly a = computed(() => this.override() ?? this.action());
  protected readonly finder = navigator.userAgent.includes('Mac') ? 'Finder' : 'Explorer';
  protected readonly title = computed(() => describeAction(this.a()));
  protected readonly label = computed(
    () =>
      ({ proposed: 'Waiting for you', running: 'Working…', done: 'Done', failed: 'Failed', declined: 'Declined', blocked: 'Blocked' } as Record<string, string>)[
        this.a().status
      ] ?? this.a().status,
  );

  protected short(t: string) {
    return t.length > 420 ? t.slice(0, 420) + '…' : t;
  }

  protected async decide(d: 'allow' | 'always' | 'deny') {
    this.busy.set(true);
    try {
      const r = await api.agentDecide(this.a().id, d);
      this.override.set(r.action);
      this.decided.emit(r);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    } finally {
      this.busy.set(false);
    }
  }

  protected reveal() {
    const p = this.a().path;
    if (p) api.revealFile(p).catch((e) => this.toasts.show(errorText(e), 'bad'));
  }
}
