import { Component, OnDestroy, OnInit, computed, inject, input, signal } from '@angular/core';
import { ActionView, AgentsOverview, api, errorText, on, Routine } from './api';
import { ActionCard, AgentAvatar } from './agent-ui';
import { ago, pct } from './format';
import { Toasts } from './toasts';

/** Inside Learning: GENIQ's team for one person (what each agent learns, its tools), the routines
 * the Observer found (k-ranked), and everything the team has done. */
@Component({
  selector: 'dm-team',
  imports: [AgentAvatar, ActionCard],
  template: `
    <div class="team-panel">
      @if (data(); as d) {
        <div class="agent-grid">
          @for (a of d.agents; track a.id) {
            <article class="agent-card compact" [style.--c]="a.color">
              <div class="agent-glow"></div>
              <div class="agent-head">
                <dm-agent [id]="a.id" [size]="40" [live]="true" />
                <div class="grow">
                  <div class="agent-name">{{ a.name }} <span class="lvl">Lv {{ a.level }}</span></div>
                  <div class="agent-role">{{ a.role }}</div>
                </div>
              </div>
              <div class="xp"><i [style.width.%]="(100 * a.xp) / a.nextXp"></i></div>
              <div class="xp-label">{{ a.xp }} / {{ a.nextXp }} XP to level {{ a.level + 1 }}</div>
              <div class="agent-sub">Learns</div>
              <ul class="learns">
                @for (l of a.learns; track l) { <li>{{ l }}</li> }
              </ul>
              <div class="agent-sub">Tools</div>
              <div class="tool-chips">
                @for (t of a.tools; track t.name) {
                  <span class="tool-chip" [attr.data-p]="t.policy" [title]="t.description">
                    <i></i>{{ toolName(t.name) }}
                    @if (t.acts && d.securityLevel >= 3) {
                      <button class="mini-toggle" (click)="toggleAlways(t.name, t.policy !== 'always')">{{ t.policy === 'always' ? 'always' : 'asks' }}</button>
                    }
                  </span>
                }
              </div>
              <div class="agent-foot">
                <span>{{ a.done }} done · {{ a.waiting }} waiting</span>
                <span class="faint">{{ a.id === 'geniq' ? 'Talks with you' : 'GENIQ brings it in' }}</span>
              </div>
            </article>
          }
        </div>

        <section class="panel chart-card routines">
          <div class="row" style="align-items: flex-start; gap: 16px; flex-wrap: wrap">
            <dm-agent id="observer" [size]="40" [live]="true" />
            <div class="grow">
              <h3>Routines the Observer found</h3>
              <p class="small muted">
                What {{ name() }} opens in the first 15 minutes after logging in, ranked (top 5). Score = recent share of logins × ln(1 + logins).
                When a routine reaches the threshold, the Observer asks at the next login whether an agent should do it every time.
              </p>
            </div>
            <div class="threshold">
              <span class="small muted">Suggest after</span>
              <div class="segmented">
                @for (n of [3, 5, 10]; track n) {
                  <button [class.on]="d.threshold === n" (click)="setThreshold(n)">{{ n }} logins</button>
                }
              </div>
            </div>
          </div>
          @for (r of d.routines; track r.id) {
            <div class="routine" [attr.data-s]="r.status">
              <span class="rank">{{ r.rank ? '#' + r.rank : '—' }}</span>
              <span class="site-dot">{{ r.key[0].toUpperCase() }}</span>
              <div class="grow">
                <div class="routine-title">{{ r.key }}</div>
                <div class="small muted">{{ r.support }} of the last {{ r.sessions }} logins · {{ pct(r.confidence) }} · score {{ r.score.toFixed(2) }}
                  @if (r.autoRuns) { · done for you {{ r.autoRuns }}× }
                </div>
                <div class="routine-bar" [title]="r.support + ' of ' + d.threshold + ' logins needed'">
                  <i [style.width.%]="Math.min(100, (100 * r.support) / d.threshold)"></i>
                </div>
              </div>
              <span class="status-chip" [attr.data-s]="r.status">{{ statusLabel(r) }}</span>
              <div class="routine-actions">
                @switch (r.status) {
                  @case ('active') { <button class="btn ghost sm" (click)="decide(r, 'stop')">Stop</button> }
                  @case ('never') { <button class="btn ghost sm" (click)="decide(r, 'watch')">Watch again</button> }
                  @default {
                    <button class="btn sm" (click)="decide(r, 'always')">Automate</button>
                    <button class="btn ghost sm" (click)="decide(r, 'never')">Never</button>
                  }
                }
              </div>
            </div>
          } @empty {
            <p class="empty-note">No routine yet. Log in a few times and open the same site soon after; the Observer ranks what you do in the first 15 minutes.</p>
          }
        </section>

        <section class="panel chart-card">
          <div class="row">
            <h3 class="grow">What GENIQ and the team did</h3>
            <span class="small faint">Files go to {{ d.folder }}</span>
          </div>
          <div class="feed">
            @for (a of d.feed; track a.id) {
              <div class="feed-row">
                <span class="feed-time">{{ ago(a.createdAt) }}</span>
                <dm-action [action]="a" (decided)="reload()" />
              </div>
            } @empty {
              <p class="empty-note">Nothing yet. Ask an agent to do something in the chat, or let the Observer find a routine.</p>
            }
          </div>
        </section>
      } @else {
        <div class="row muted"><span class="spinner"></span> Waking the team…</div>
      }
    </div>
  `,
})
export class TeamPanel implements OnInit, OnDestroy {
  readonly profileId = input.required<number>();
  private readonly toasts = inject(Toasts);
  protected readonly Math = Math;
  protected readonly pct = pct;
  protected readonly ago = ago;
  protected readonly data = signal<AgentsOverview | null>(null);
  readonly personName = input('this person');
  protected readonly name = computed(() => this.personName());
  private unlisten: (() => void)[] = [];
  private timer: ReturnType<typeof setInterval> | null = null;

  async ngOnInit() {
    await this.reload();
    this.unlisten.push(await on('learning-updated', () => this.reload()));
    this.timer = setInterval(() => this.reload(), 20_000);
  }

  ngOnDestroy() {
    this.unlisten.forEach((u) => u());
    if (this.timer) clearInterval(this.timer);
  }

  async reload() {
    try {
      this.data.set(await api.agentsOverview(this.profileId()));
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected toolName(t: string) {
    return t.replace('_', ' ');
  }

  protected statusLabel(r: Routine) {
    return ({ watching: 'Watching', ready: 'Will ask at login', active: 'Done for you', never: 'Turned off', dismissed: 'Dismissed' } as Record<string, string>)[r.status] ?? r.status;
  }

  protected async setThreshold(n: number) {
    try {
      await api.setRoutineThreshold(n);
      await this.reload();
      this.toasts.show(`The Observer will suggest a routine after ${n} logins.`, 'ok');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async decide(r: Routine, d: 'always' | 'never' | 'stop' | 'watch') {
    try {
      const res = await api.routineDecide(r.id, d);
      await this.reload();
      this.toasts.show(
        d === 'always'
          ? `Done. GENIQ will open ${r.key} for you at every login${res.action?.status === 'done' ? ', and just opened it now' : ''}.`
          : d === 'stop'
            ? `Stopped. The Observer keeps watching ${r.key}.`
            : d === 'never'
              ? `OK, the Observer won't suggest ${r.key}.`
              : `Watching ${r.key} again.`,
        'ok',
      );
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async toggleAlways(tool: string, on: boolean) {
    try {
      await api.setToolAlways(this.profileId(), tool, on);
      await this.reload();
      this.toasts.show(on ? `Agents can now ${tool.replace('_', ' ')} without asking.` : `Agents will ask before they ${tool.replace('_', ' ')}.`);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }
}

export type { ActionView };
