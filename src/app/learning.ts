import { TeamPanel } from './agents';
import { Component, OnDestroy, OnInit, computed, inject, input, signal } from '@angular/core';
import { api, Card, errorText, Insights, MapPoint, on, Overview, VectorMap } from './api';
import { BrainIcon } from './brain-icon';
import { BarRow, Bars, Column, Columns, GROUPS, groupOf, Heatmap, Ring, VectorMapView } from './charts';
import { ago, dayOf, clockOf, dur, initial, pct } from './format';
import { Toasts } from './toasts';

type Section = 'map' | 'behavior' | 'habits' | 'sessions' | 'team' | 'how';

interface Step {
  title: string;
  short: string;
  body: string;
  stat: string;
}

/** The Learning tab: every person, and for each one what GENIQ has learned, from real data. */
@Component({
  selector: 'dm-learning',
  imports: [BrainIcon, Bars, Heatmap, Columns, Ring, VectorMapView, TeamPanel],
  template: `
    <div class="content learn">
      @if (selectedId() === null) {
        <section class="learn-hero">
          <div class="orb"><dm-brain [size]="46" [glow]="true" /></div>
          <div class="grow">
            <h1>Learning</h1>
            <p class="muted">
              What GENIQ has learned about each person on this computer. Every number comes from real use: which browser was in front,
              the pages each profile's Chrome visited, sessions, and what Claude wrote after each session.
            </p>
          </div>
          <button class="btn" (click)="loadOverview()">Refresh</button>
        </section>

        @if (overview(); as o) {
          <div class="tiles">
            <div class="tile"><span class="tile-k">People</span><span class="tile-v">{{ o.totals.profiles }}</span></div>
            <div class="tile"><span class="tile-k">Browsing observed</span><span class="tile-v">{{ dur(o.totals.observedSeconds) }}</span></div>
            <div class="tile"><span class="tile-k">Activity samples</span><span class="tile-v">{{ o.totals.samples.toLocaleString() }}</span></div>
            <div class="tile"><span class="tile-k">Pages from Chrome history</span><span class="tile-v">{{ o.totals.visits.toLocaleString() }}</span></div>
            <div class="tile"><span class="tile-k">Memories (vectors)</span><span class="tile-v">{{ o.totals.memories.toLocaleString() }}</span></div>
          </div>

          <h2 class="section-title">People</h2>
          <div class="person-grid">
            @for (c of o.cards; track c.id) {
              <button class="person" (click)="open(c.id)">
                <div class="person-top">
                  <span class="avatar lg" [class.user]="c.role !== 'admin'">{{ initial(c.name) }}</span>
                  <div class="grow">
                    <div class="person-name">{{ c.name }}</div>
                    <span class="badge" [class.admin]="c.securityLevel === 3" [class.restricted]="c.securityLevel === 1">{{ c.securityLabel }}</span>
                  </div>
                  <dm-ring [value]="c.readiness" [size]="58" [stroke]="5"><b>{{ pct(c.readiness) }}</b></dm-ring>
                </div>
                <dl class="person-facts">
                  <div><dt>In GENIQ</dt><dd>{{ dur(c.appSeconds) }}</dd></div>
                  <div><dt>Active browsing</dt><dd>{{ dur(c.activeSeconds) }}</dd></div>
                  <div><dt>Sessions</dt><dd>{{ c.sessions }}</dd></div>
                  <div><dt>Top site</dt><dd>{{ c.topSite ?? '—' }}</dd></div>
                </dl>
                <div class="person-foot">
                  <span>Last active {{ ago(c.lastActive) }}</span>
                  <span>{{ c.memories }} memories →</span>
                </div>
              </button>
            }
          </div>
          @if (nothingYet()) {
            <div class="panel empty-state">
              <dm-brain [size]="28" />
              <div>
                <div style="font-weight: 650">Nothing to learn from yet</div>
                <div class="small muted">Open a profile on the Home tab and use its browsers. GENIQ samples every 5 seconds and reads each profile's Chrome history every few minutes.</div>
              </div>
            </div>
          }
        } @else {
          <div class="row muted"><span class="spinner"></span> Reading what GENIQ has learned…</div>
        }
      } @else {
        <button class="btn ghost sm back" (click)="close()">← All people</button>
        @if (insights(); as i) {
          <section class="panel person-head">
            <span class="avatar xl" [class.user]="i.card.role !== 'admin'">{{ initial(i.card.name) }}</span>
            <div class="grow">
              <div class="row" style="gap: 10px">
                <h1>{{ i.card.name }}</h1>
                <span class="badge" [class.admin]="i.card.role === 'admin'">{{ i.card.role }}</span>
              </div>
              <div class="head-meta">
                <label class="row" style="gap: 6px">
                  Security
                  <select class="select sm" [value]="i.card.securityLevel" (change)="setLevel($any($event.target).value)">
                    <option value="3">Level 3 · Admin</option>
                    <option value="2">Level 2 · Standard</option>
                    <option value="1">Level 1 · Restricted</option>
                  </select>
                </label>
                <span>First seen {{ ago(i.firstSeen) }}</span>
                <span>Last active {{ ago(i.card.lastActive) }}</span>
              </div>
              @if (i.persona) {
                <p class="persona">“{{ i.persona }}” <span class="claude-tag">✦ Claude</span></p>
              } @else {
                <p class="persona muted">No persona yet. Claude writes one after it reflects on a session.</p>
              }
            </div>
            <dm-ring [value]="i.card.readiness" [size]="96" [stroke]="8">
              <b>{{ pct(i.card.readiness) }}</b><span>agent ready</span>
            </dm-ring>
          </section>

          <div class="tiles">
            <div class="tile"><span class="tile-k">In GENIQ</span><span class="tile-v">{{ dur(i.card.appSeconds) }}</span></div>
            <div class="tile"><span class="tile-k">Active browsing</span><span class="tile-v">{{ dur(i.card.activeSeconds) }}</span></div>
            <div class="tile"><span class="tile-k">In front</span><span class="tile-v">{{ dur(i.card.focusedSeconds) }}</span></div>
            <div class="tile"><span class="tile-k">Sessions</span><span class="tile-v">{{ i.card.sessions }}</span></div>
            <div class="tile"><span class="tile-k">Sites</span><span class="tile-v">{{ i.sites.length }}</span></div>
            <div class="tile"><span class="tile-k">Memories</span><span class="tile-v">{{ i.card.memories }}</span></div>
          </div>

          <nav class="seg-tabs" role="tablist">
            @for (t of tabs; track t.key) {
              <button role="tab" [class.on]="section() === t.key" (click)="section.set(t.key)">{{ t.label }}</button>
            }
          </nav>

          @switch (section()) {
            @case ('map') {
              <div class="map-wrap">
                <div class="panel chart-card">
                  <div class="map-head">
                    <div class="grow">
                      <h3>Training data, as vectors</h3>
                      <p class="small muted">Each dot is one memory about {{ i.card.name }}, turned into {{ map()?.dims ?? 256 }} numbers. Dots close together mean similar things.</p>
                    </div>
                    <div class="legend">
                      @for (g of groups; track g.key) {
                        <button class="legend-item" [class.off]="hidden().includes(g.key)" (click)="toggleGroup(g.key)">
                          <i [style.background]="g.color"></i>{{ g.label }} <span class="faint">{{ groupCount(g.key) }}</span>
                        </button>
                      }
                      <button class="btn ghost sm" (click)="showList.set(!showList())">{{ showList() ? 'Show map' : 'Show as list' }}</button>
                    </div>
                  </div>
                  @if (map(); as m) {
                    @if (m.points.length === 0) {
                      <div class="map-empty">No memories yet. They appear after a few minutes of browsing in this profile.</div>
                    } @else if (showList()) {
                      <div class="table-wrap">
                        <table class="table">
                          <thead><tr><th>Memory</th><th>Group</th><th>Type</th><th class="num">Weight</th></tr></thead>
                          <tbody>
                            @for (p of m.points; track p.id) {
                              <tr (click)="pickPoint(p)" [class.sel]="mapPick() === p.id">
                                <td>{{ p.label }}</td><td>{{ groupLabel(p.kind) }}</td><td>{{ p.kind }}</td><td class="num">{{ p.weight.toFixed(1) }}</td>
                              </tr>
                            }
                          </tbody>
                        </table>
                      </div>
                    } @else {
                      <dm-vmap [map]="m" [hidden]="hidden()" [selectedId]="mapPick()" (picked)="pickPoint($event)" />
                    }
                    <p class="small faint map-note">
                      The two axes are the directions that keep the most variation (PCA): across keeps {{ pct(m.variance[0]) }}, up-down {{ pct(m.variance[1]) }}.
                      Labels are groups found by k-means, named by their most common words. Showing {{ m.points.length }} of {{ m.total }} memories.
                    </p>
                  }
                </div>
                <aside class="panel chart-card map-side">
                  @if (picked(); as p) {
                    <span class="kind-chip" [style.color]="colorOf(p.kind)" [style.border-color]="colorOf(p.kind)">{{ groupLabel(p.kind) }} · {{ p.kind }}</span>
                    <h3 style="margin-top: 10px">{{ p.label }}</h3>
                    <p class="memory-text">{{ p.text }}</p>
                    <div class="small faint">Weight {{ p.weight.toFixed(1) }}</div>
                    <div class="group-title">Closest memories</div>
                    @for (n of p.neighbors; track n[0]) {
                      @if (pointById(n[0]); as q) {
                        <button class="near" (click)="pickPoint(q)">
                          <i [style.background]="colorOf(q.kind)"></i>
                          <span class="grow">{{ q.label }}</span>
                          <span class="faint">{{ (n[1] * 100).toFixed(0) }}%</span>
                        </button>
                      }
                    } @empty {
                      <p class="small muted">Nothing close yet.</p>
                    }
                  } @else {
                    <h3>Click a dot</h3>
                    <p class="small muted">See what the memory says, and the memories closest to it. Similarity is the cosine between the two vectors (100% means the same words).</p>
                    <div class="group-title">What's in the memory</div>
                    @for (k of i.memoryKinds; track k[0]) {
                      <div class="kv"><span><i class="dot-c" [style.background]="colorOf(k[0])"></i>{{ kindLabel(k[0]) }}</span><b>{{ k[1] }}</b></div>
                    }
                  }
                </aside>
              </div>
            }

            @case ('behavior') {
              <div class="grid-2">
                <div class="panel chart-card">
                  <h3>Where the time goes</h3>
                  <p class="small muted">Time each site was the window in front.</p>
                  <dm-bars [rows]="siteRows()" [fmt]="dur" empty="No site has been in front yet." />
                </div>
                <div class="panel chart-card">
                  <h3>When {{ i.card.name }} is active</h3>
                  <p class="small muted">{{ heatIsVisits() ? 'Pages visited, by day and hour (no active time tracked yet).' : 'Active time by day of week and hour.' }}</p>
                  <dm-heat [grid]="heat()" [fmt]="heatFmt()" [caption]="heatIsVisits() ? 'pages visited' : 'active time'" />
                </div>
                <div class="panel chart-card">
                  <h3>The last 14 days</h3>
                  <p class="small muted">Active time per day.</p>
                  <dm-cols [items]="dayCols()" [fmt]="dur" />
                </div>
                <div class="panel chart-card">
                  <h3>Desktops and browsers</h3>
                  <p class="small muted">Time in front on each desktop and in each browser.</p>
                  <div class="two-bars">
                    <dm-bars [rows]="deskRows()" [fmt]="dur" empty="No desktop data yet." />
                    <dm-bars [rows]="browserRows()" [fmt]="dur" empty="No browser data yet." />
                  </div>
                </div>
              </div>
              <div class="panel chart-card explain-row">
                <div><b>Open</b> {{ dur(i.card.openSeconds) }}<span>windows were open (all browsers added up)</span></div>
                <div><b>In front</b> {{ dur(i.card.focusedSeconds) }}<span>the browser window was the one in front</span></div>
                <div><b>Active</b> {{ dur(i.card.activeSeconds) }}<span>in front and keyboard or mouse used in the last minute</span></div>
              </div>
            }

            @case ('habits') {
              <div class="grid-2">
                <div class="panel chart-card">
                  <h3>Right now</h3>
                  @if (i.prediction.last) {
                    <p class="muted">Last site: <b style="color: var(--text)">{{ i.prediction.last }}</b></p>
                    <p class="small muted" style="margin-top: 10px">Most likely next:</p>
                    <dm-bars [rows]="nextRows()" [fmt]="pct" empty="Not enough habits after this site yet." />
                  } @else {
                    <p class="small muted">No browsing yet, so there's nothing to predict.</p>
                  }
                </div>
                <div class="panel chart-card">
                  <h3>Is it getting smarter?</h3>
                  <div class="mini-tiles">
                    <div><span>First guess right</span><b>{{ pct(i.prediction.hit1) }}</b></div>
                    <div><span>Right in top 3</span><b>{{ pct(i.prediction.hit3) }}</b></div>
                    <div><span>Guesses checked</span><b>{{ i.prediction.evaluated }}</b></div>
                  </div>
                  <dm-cols [items]="accuracyCols()" [top]="1" [fmt]="pct" />
                  <p class="small faint">
                    GENIQ replays everything in order. Before each switch it guesses the next site using only what it had learned up to then, then checks.
                    Columns show the share of top-3 guesses that were right each day.
                  </p>
                </div>
              </div>
              <div class="panel chart-card">
                <h3>Habits</h3>
                <p class="small muted">After one site, where {{ i.card.name }} goes next ({{ i.transitionsSeen }} steps seen).</p>
                @for (t of i.transitions; track t.from + t.to) {
                  <div class="habit">
                    <span class="habit-from">{{ t.from }}</span>
                    <span class="habit-arrow">→</span>
                    <span class="habit-to">{{ t.to }}</span>
                    <span class="bar-track"><i [style.width.%]="t.probability * 100"></i></span>
                    <span class="habit-p">{{ pct(t.probability) }} · {{ t.count }}×</span>
                  </div>
                } @empty {
                  <p class="empty-note">Habits appear once {{ i.card.name }} moves between sites a few times.</p>
                }
              </div>
            }

            @case ('sessions') {
              <div class="grid-2 sessions-grid">
                <div class="panel chart-card">
                  <div class="row">
                    <h3 class="grow">Sessions</h3>
                    <button class="btn sm" [disabled]="reflecting() !== null" (click)="reflect(null)">
                      @if (reflecting() === 0) { <span class="spinner"></span> } ✦ Reflect on the last session
                    </button>
                  </div>
                  @for (s of i.sessions; track s.id) {
                    <div class="session">
                      <div class="session-top">
                        <b>{{ dayOf(s.startedAt) }}, {{ clockOf(s.startedAt) }}</b>
                        <span class="muted">{{ dur(s.seconds) }} · {{ dur(s.active) }} active</span>
                        @if (s.current) { <span class="badge ok">Now</span> }
                        <span class="grow"></span>
                        @if (!s.byClaude && !s.current) {
                          <button class="btn ghost sm" [disabled]="reflecting() !== null" (click)="reflect(s.id)">
                            @if (reflecting() === s.id) { <span class="spinner"></span> } ✦ Reflect
                          </button>
                        }
                      </div>
                      <p class="session-text">{{ s.summary }} @if (s.byClaude) { <span class="claude-tag">✦ Claude</span> }</p>
                      <div class="chips">
                        @for (h of s.topHosts; track h[0]) { <span class="pill">{{ h[0] }} · {{ dur(h[1]) }}</span> }
                      </div>
                    </div>
                  } @empty {
                    <p class="empty-note">No sessions yet. A session starts each time this profile is picked.</p>
                  }
                </div>
                <div class="panel chart-card">
                  <h3>What Claude has learned</h3>
                  <p class="small muted">After a session, Claude Opus 5.5 reads its record and writes lasting facts. They become memories (and dots on the map).</p>
                  @for (f of i.facts; track f) {
                    <div class="fact"><span class="fact-mark">✦</span>{{ f }}</div>
                  } @empty {
                    <p class="empty-note">No facts yet. Use “Reflect” on a finished session.</p>
                  }
                </div>
              </div>
            }

            @case ('how') {
              <div class="panel chart-card how">
                <h3>How GENIQ learns {{ i.card.name }}</h3>
                <p class="small muted">Click a step. The numbers are {{ i.card.name }}'s, right now.</p>
                <div class="steps">
                  @for (s of steps(); track s.title; let n = $index) {
                    <button class="step" [class.on]="step() === n" (click)="step.set(n)">
                      <span class="step-n">{{ n + 1 }}</span>
                      <span class="step-title">{{ s.title }}</span>
                      <span class="step-short">{{ s.short }}</span>
                    </button>
                  }
                </div>
                @if (steps()[step()]; as s) {
                  <div class="step-body">
                    <div class="grow">
                      <h3>{{ step() + 1 }}. {{ s.title }}</h3>
                      <p>{{ s.body }}</p>
                    </div>
                    <div class="step-stat">{{ s.stat }}</div>
                  </div>
                  @if (step() === steps().length - 1) {
                    <div class="readiness">
                      @for (r of i.readiness; track r.label) {
                        <div class="ready-row">
                          <span class="ready-label">{{ r.label }}</span>
                          <span class="bar-track"><i [style.width.%]="r.value * 100"></i></span>
                          <span class="ready-detail">{{ r.detail }}</span>
                        </div>
                      }
                    </div>
                  }
                }
                <p class="small faint privacy">
                  Privacy: everything is stored on this computer. GENIQ records web addresses and page titles, never what's typed into pages.
                  When you ask the chat a question, or a session is reflected on, a short summary of the person's data is sent to Claude.
                </p>
              </div>
            }

            @case ('team') {
              <dm-team [profileId]="i.card.id" [personName]="i.card.name" />
            }
          }
        } @else {
          <div class="row muted"><span class="spinner"></span> Loading…</div>
        }
      }
    </div>
  `,
})
export class Learning implements OnInit, OnDestroy {
  readonly startWith = input<number | null>(null);
  private readonly toasts = inject(Toasts);

  protected readonly dur = dur;
  protected readonly pct = pct;
  protected readonly ago = ago;
  protected readonly initial = initial;
  protected readonly dayOf = dayOf;
  protected readonly clockOf = clockOf;
  protected readonly groups = GROUPS;
  protected readonly tabs: { key: Section; label: string }[] = [
    { key: 'map', label: 'Vector map' },
    { key: 'behavior', label: 'Behavior' },
    { key: 'habits', label: 'Habits & predictions' },
    { key: 'sessions', label: 'Sessions' },
    { key: 'team', label: 'Team & routines' },
    { key: 'how', label: 'How it learns' },
  ];

  protected readonly overview = signal<Overview | null>(null);
  protected readonly selectedId = signal<number | null>(null);
  protected readonly insights = signal<Insights | null>(null);
  protected readonly map = signal<VectorMap | null>(null);
  protected readonly section = signal<Section>('map');
  protected readonly hidden = signal<string[]>([]);
  protected readonly mapPick = signal<number | null>(null);
  protected readonly showList = signal(false);
  protected readonly step = signal(0);
  protected readonly reflecting = signal<number | null>(null);
  private unlisten: (() => void)[] = [];

  protected readonly nothingYet = computed(() => {
    const o = this.overview();
    return !!o && o.totals.samples === 0 && o.totals.visits === 0;
  });
  protected readonly picked = computed(() => this.map()?.points.find((p) => p.id === this.mapPick()) ?? null);
  protected readonly siteRows = computed<BarRow[]>(() =>
    (this.insights()?.sites ?? [])
      .filter((s) => s.focused > 0)
      .slice(0, 8)
      .map((s) => ({ label: s.host, value: s.focused, note: `${s.visits} visits${s.title ? ' · ' + s.title : ''}` })),
  );
  protected readonly heatIsVisits = computed(() => {
    const i = this.insights();
    return !!i && i.heatActive.flat().every((v) => !v) && i.heatVisits.flat().some((v) => v > 0);
  });
  protected readonly heat = computed(() => (this.heatIsVisits() ? this.insights()!.heatVisits : this.insights()?.heatActive ?? []));
  protected readonly heatFmt = computed(() => (this.heatIsVisits() ? (v: number) => `${v} pages` : (v: number) => `${dur(v)} active`));
  protected readonly dayCols = computed<Column[]>(() => (this.insights()?.days ?? []).map((d) => ({ label: d.label, value: d.active, note: `${d.visits} pages` })));
  protected readonly accuracyCols = computed<Column[]>(() =>
    (this.insights()?.days ?? []).map((d) => ({ label: d.label, value: d.accuracy, note: d.guesses ? `${d.guesses} guesses` : 'no guesses' })),
  );
  protected readonly deskRows = computed<BarRow[]>(() => (this.insights()?.desktops ?? []).map(([d, s]) => ({ label: `Desktop ${d}`, value: s })));
  protected readonly browserRows = computed<BarRow[]>(() => (this.insights()?.browsers ?? []).map(([b, s]) => ({ label: `Browser ${b}`, value: s })));
  protected readonly nextRows = computed<BarRow[]>(() => (this.insights()?.prediction.next ?? []).map(([h, p]) => ({ label: h, value: p })));

  protected readonly steps = computed<Step[]>(() => {
    const i = this.insights();
    if (!i) return [];
    const c = i.card;
    const facts = i.memoryKinds.find((k) => k[0] === 'fact')?.[1] ?? 0;
    return [
      {
        title: 'Observe',
        short: 'every 5 seconds',
        body: 'While a profile is open, GENIQ looks at its browsers every 5 seconds: the site each one shows, which window is in front, and whether the keyboard or mouse was used in the last minute. It records web addresses and titles only, never what is typed into pages.',
        stat: `${c.samples.toLocaleString()} samples`,
      },
      {
        title: 'Sessions',
        short: 'one per visit',
        body: 'Picking a profile starts a session; switching profiles or quitting ends it. Time in GENIQ is all the sessions added up. Each session is the unit GENIQ learns from.',
        stat: `${c.sessions} sessions · ${dur(c.appSeconds)}`,
      },
      {
        title: 'History',
        short: 'from its own Chrome',
        body: "Each profile has its own Chrome, so its history belongs to that person alone. Every few minutes GENIQ reads the new pages from that history, including time spent when GENIQ wasn't watching.",
        stat: `${c.visits.toLocaleString()} pages`,
      },
      {
        title: 'Memories',
        short: 'text becomes vectors',
        body: 'GENIQ writes short memories about the person: a site and how it is used, a page, a session, a habit. Each one becomes 256 numbers: every word falls into one of 256 slots. Memories that share words get similar numbers, and that is what the vector map draws. The chat searches these to find what fits a question.',
        stat: `${c.memories} memories`,
      },
      {
        title: 'Habits',
        short: 'what comes next',
        body: 'From the order of sites, GENIQ counts “after A comes B” and guesses the next site. It grades itself honestly: it replays history in order and checks every guess before learning from that step.',
        stat: `${i.transitionsSeen} steps · ${pct(i.prediction.hit3)} right`,
      },
      {
        title: 'Reflection',
        short: 'Claude reads each session',
        body: 'After a session ends, Claude Opus 5.5 reads its record and writes a summary, lasting facts and a persona. The facts become memories too, so every later answer and prediction has more to work with. This is how each session trains the profile.',
        stat: `${facts} facts`,
      },
      {
        title: 'Agent',
        short: 'how ready',
        body: 'Once GENIQ knows a person well enough, their profile can become an agent that works the way they do. Readiness adds up five things, shown below. It only goes up with real use.',
        stat: `${pct(c.readiness)} ready`,
      },
    ];
  });

  async ngOnInit() {
    this.unlisten.push(
      await on<{ profileId: number }>('learning-updated', (e) => {
        if (this.selectedId() === e.profileId) this.loadProfile(e.profileId, false);
        else if (this.selectedId() === null) this.loadOverview();
      }),
    );
    const start = this.startWith();
    if (start !== null) this.open(start);
    else this.loadOverview();
  }

  ngOnDestroy() {
    this.unlisten.forEach((u) => u());
  }

  async loadOverview() {
    try {
      this.overview.set(await api.learningOverview());
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async open(id: number) {
    this.selectedId.set(id);
    this.insights.set(null);
    this.map.set(null);
    this.mapPick.set(null);
    await this.loadProfile(id, true);
  }

  private async loadProfile(id: number, withMap: boolean) {
    try {
      const [i, m] = await Promise.all([api.learningProfile(id), withMap || this.map() ? api.vectorMap(id) : Promise.resolve(this.map())]);
      if (this.selectedId() !== id) return;
      this.insights.set(i);
      this.map.set(m);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected close() {
    this.selectedId.set(null);
    this.loadOverview();
  }

  protected async setLevel(value: string) {
    const id = this.selectedId();
    if (id === null) return;
    try {
      await api.setSecurityLevel(id, Number(value));
      await this.loadProfile(id, false);
      this.toasts.show('Security level saved.', 'ok');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async reflect(sessionId: number | null) {
    const id = this.selectedId();
    if (id === null) return;
    this.reflecting.set(sessionId ?? 0);
    try {
      const r = await api.reflect(id, sessionId);
      this.toasts.show(`Claude learned ${r.facts.length} thing${r.facts.length === 1 ? '' : 's'} from that session.`, 'ok');
      await this.loadProfile(id, true);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    } finally {
      this.reflecting.set(null);
    }
  }

  protected toggleGroup(key: string) {
    this.hidden.update((h) => (h.includes(key) ? h.filter((k) => k !== key) : [...h, key]));
  }

  protected groupCount(key: string) {
    return this.map()?.points.filter((p) => groupOf(p.kind).key === key).length ?? 0;
  }

  protected pickPoint(p: MapPoint | null) {
    this.mapPick.set(p ? p.id : null);
  }

  protected pointById(id: number) {
    return this.map()?.points.find((p) => p.id === id) ?? null;
  }

  protected colorOf(kind: string) {
    return groupOf(kind).color;
  }

  protected groupLabel(kind: string) {
    return groupOf(kind).label;
  }

  protected kindLabel(kind: string) {
    return ({ site: 'Sites', page: 'Pages', session: 'Sessions', habit: 'Habits', fact: 'Facts from Claude' } as Record<string, string>)[kind] ?? kind;
  }
}

export type { Card };
