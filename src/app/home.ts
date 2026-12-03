import { Component, HostListener, OnDestroy, OnInit, computed, inject, input, output, signal } from '@angular/core';
import { api, AppInfo, Check, errorText, inApp, on, Profile, Progress, Recap, RestoreReport, Slot } from './api';
import { ChatBus } from './agent-ui';
import { Toasts } from './toasts';
import { UploadDialog } from './upload';

interface DesktopGroup {
  desktop: number;
  slots: Slot[];
}

/** A profile's home: setup checklist, "Open my browsers", the desktop board, and the browser editor. */
@Component({
  selector: 'dm-home',
  imports: [UploadDialog],
  template: `
    <div class="content">
      <div class="hero">
        <div class="grow">
          <h1>{{ greeting() }}, {{ profile().name }}</h1>
          <p class="muted">
            {{ slots().length }} browsers on {{ desktops().length }} desktop{{ desktops().length === 1 ? '' : 's' }}
            @if (liveCount() > 0) {
              · <span style="color: var(--ok)">{{ liveCount() }} open now</span>
            }
          </p>
        </div>
        <div class="actions">
          <button class="btn ghost" (click)="showNumbers()" [disabled]="liveCount() === 0" title="Show each browser's number">Show numbers</button>
          <button class="btn" (click)="save()" [disabled]="liveCount() === 0">Save what's open</button>
          <button class="btn" (click)="openUpload(null)">Upload image <span class="kbd">{{ mod }}U</span></button>
          <button class="btn primary big" (click)="open(false)" [disabled]="progress() !== null">
            {{ liveCount() > 0 ? 'Reopen my browsers' : 'Open my browsers' }}
          </button>
        </div>
      </div>

      @if (problems().length > 0 && !setupOpen()) {
        <section class="panel setup-bar">
          <span class="dot"></span>
          <div class="grow">
            <b>{{ problems().length }} setup step{{ problems().length === 1 ? '' : 's' }} left</b>
            <span class="muted"> · {{ problems()[0].title }}</span>
          </div>
          @if (problems()[0].fix) {
            <button class="btn sm" [disabled]="fixing() === problems()[0].id" (click)="fix(problems()[0])">
              @if (fixing() === problems()[0].id) { <span class="spinner"></span> }
              {{ problems()[0].fixLabel }}
            </button>
          }
          <button class="btn ghost sm" (click)="setupOpen.set(true)">Details</button>
        </section>
      }

      @if (problems().length > 0 && setupOpen()) {
        <section class="panel setup">
          <div class="setup-head">
            <h3 class="grow">Finish setup so GENIQ can put browsers on the right desktops</h3>
            <span class="badge warn">{{ problems().length }} to do</span>
            <button class="btn ghost sm" (click)="setupOpen.set(false)">Hide</button>
          </div>
          @for (c of problems(); track c.id) {
            <div class="check">
              <span class="dot"></span>
              <div class="text">
                <div class="title">{{ c.title }}</div>
                <div class="detail">{{ c.detail }}</div>
              </div>
              @if (c.fix) {
                <button class="btn sm" [disabled]="fixing() === c.id" (click)="fix(c)">
                  @if (fixing() === c.id) { <span class="spinner"></span> }
                  {{ c.fixLabel }}
                </button>
              }
            </div>
          }
          <div class="row small faint" style="padding: 4px 0 10px">
            <span class="grow">{{ okCount() }} of {{ checks().length }} done</span>
            <button class="btn ghost sm" (click)="loadChecks()">Check again</button>
          </div>
        </section>
      }

      @if (confirmReplace() > 0) {
        <section class="panel notice">
          <div class="grow">
            <div style="font-weight: 600">You already have {{ confirmReplace() }} browser{{ confirmReplace() === 1 ? '' : 's' }} open</div>
            <div class="small muted">Close them and open your saved layout again?</div>
          </div>
          <button class="btn" (click)="confirmReplace.set(0)">Keep them</button>
          <button class="btn primary" (click)="open(true)">Close and reopen</button>
        </section>
      }

      @if (progress(); as p) {
        <section class="panel progress">
          <div class="row">
            <span class="spinner"></span>
            <span style="font-weight: 600" class="grow">{{ p.message }}…</span>
            <span class="small muted">{{ p.done }} of {{ p.total }}</span>
          </div>
          <div class="bar"><i [style.width.%]="p.total ? (100 * p.done) / p.total : 5"></i></div>
        </section>
      }

      @if (report(); as r) {
        <section class="panel report">
          <div class="grow">
            <div style="font-weight: 650; font-size: 15px">
              {{ r.opened === r.total ? 'All ' + r.total + ' browsers are open' : 'Opened ' + r.opened + ' of ' + r.total + ' browsers' }}
              @if (r.switchedDesktops) { <span class="muted" style="font-weight: 500">· on their desktops</span> }
            </div>
            <div class="items">
              @for (i of r.items; track i.number) {
                <span class="pill" [class.ok]="i.ok" [class.bad]="!i.ok" [title]="i.note || ''">
                  Browser {{ i.number }} · Desktop {{ i.landedOn ?? i.desktop }}
                </span>
              }
            </div>
            @for (n of r.notes; track n) {
              <p class="small muted" style="margin-top: 8px">{{ n }}</p>
            }
          </div>
          <button class="btn ghost sm" (click)="report.set(null)">✕</button>
        </section>
      }

      <div class="board-wrap" [class.no-editor]="!selectedSlot()">
        <div class="board">
          @for (d of desktops(); track d.desktop) {
            <section class="panel desk" [class.empty]="d.slots.length === 0">
              <div class="desk-head">
                <h3>Desktop {{ d.desktop }}</h3>
                <span class="count grow">{{ d.slots.length }} browser{{ d.slots.length === 1 ? '' : 's' }}</span>
                <button class="btn ghost sm" [disabled]="locked()" (click)="addSlot(d.desktop)">+ Browser</button>
              </div>
              <div class="screen">
                @for (s of d.slots; track s.number) {
                  <button
                    class="slot"
                    [class.sel]="selected() === s.number"
                    [class.has-image]="!!s.thumb"
                    [style.left.%]="box(s).left"
                    [style.top.%]="box(s).top"
                    [style.width.%]="box(s).width"
                    [style.height.%]="box(s).height"
                    [style.background-image]="bg(s.thumb)"
                    (click)="select(s.number)"
                    [attr.aria-label]="'Browser ' + s.number"
                  >
                    <span class="num">{{ s.number }}</span>
                    <span class="host">{{ label(s) }}</span>
                  </button>
                }
                @if (d.slots.length === 0) {
                  <span>No browsers on this desktop</span>
                }
              </div>
            </section>
          }
          <section class="panel desk empty">
            <div class="desk-head">
              <h3 class="faint">Desktop {{ desktops().length + 1 }}</h3>
            </div>
            <div class="screen">
              <button class="btn" [disabled]="locked()" (click)="addSlot(desktops().length + 1)">+ Add a browser here</button>
            </div>
          </section>
        </div>

        @if (selectedSlot(); as s) {
          <aside class="panel editor">
            <div class="row">
              <h2 class="grow">Browser {{ s.number }}</h2>
              <button class="btn ghost sm" (click)="selected.set(null)" aria-label="Close">✕</button>
            </div>
            <div class="thumb" [style.background-image]="bg(s.thumb)">
              @if (!s.thumb) { <span>No image</span> }
            </div>
            <div class="row">
              <button class="btn sm" (click)="openUpload(s.number)">{{ s.thumb ? 'Change image' : 'Upload image' }}</button>
              @if (s.image) {
                <button class="btn ghost sm" [disabled]="locked()" (click)="removeImage(s)">Remove image</button>
              }
            </div>
            @if (locked()) {
              <div class="hint">Your browsers are open, so GENIQ is saving what's on screen. Change addresses in Chrome, or close the browsers to edit here.</div>
            }
            <label class="field">
              <span>Desktop</span>
              <select class="select" [disabled]="locked()" [value]="s.desktop" (change)="setDesktop(s, $any($event.target).value)">
                @for (n of desktopChoices(); track n) {
                  <option [value]="n">Desktop {{ n }}</option>
                }
              </select>
            </label>
            <label class="field">
              <span>Web addresses (one per line, each one a tab)</span>
              <textarea
                class="textarea"
                [disabled]="locked()"
                [value]="addresses(s)"
                (change)="setAddresses(s, $any($event.target).value)"
                placeholder="gmail.com"
              ></textarea>
            </label>
            <button class="btn ghost sm danger" style="align-self: flex-start" [disabled]="locked()" (click)="removeSlot(s)">Remove this browser</button>
          </aside>
        }
      </div>

      <div class="footer">
        <span>GENIQ {{ info()?.version }}</span>
        <span class="grow">Your data stays on this computer.</span>
        @if (!inApp) { <span>Preview mode</span> }
      </div>
    </div>

    @if (uploadOpen()) {
      <dm-upload
        [profile]="profile()"
        [slots]="slots()"
        [presetSlot]="uploadSlot()"
        (close)="uploadOpen.set(false)"
        (applied)="slots.set($event)"
      />
    }
  `,
})
export class Home implements OnInit, OnDestroy {
  readonly profile = input.required<Profile>();
  readonly info = input<AppInfo | null>(null);
  readonly autoOpen = input(false);
  readonly initialOpen = input(0);
  /** Last session's "where you left off", when the profile was just picked. */
  readonly recap = input<Recap | null>(null);
  /** True right after the person picked their profile (a "login"). */
  readonly login = input(false);
  readonly switchProfile = output<void>();
  protected readonly setupOpen = signal(false);
  private readonly bus = inject(ChatBus);

  private readonly toasts = inject(Toasts);
  protected readonly inApp = inApp;
  protected readonly mod = navigator.userAgent.includes('Mac') ? '⌘' : 'Ctrl+';
  protected readonly slots = signal<Slot[]>([]);
  protected readonly checks = signal<Check[]>([]);
  protected readonly progress = signal<Progress | null>(null);
  protected readonly report = signal<RestoreReport | null>(null);
  protected readonly selected = signal<number | null>(null);
  protected readonly uploadOpen = signal(false);
  protected readonly uploadSlot = signal<number | null>(null);
  protected readonly fixing = signal<string | null>(null);
  protected readonly confirmReplace = signal(0);
  protected readonly liveCount = signal(0);
  private unlisten: (() => void)[] = [];

  protected readonly problems = computed(() => this.checks().filter((c) => !c.ok));
  protected readonly okCount = computed(() => this.checks().filter((c) => c.ok).length);
  protected readonly locked = computed(() => this.liveCount() > 0);
  protected readonly selectedSlot = computed(() => this.slots().find((s) => s.number === this.selected()) ?? null);
  protected readonly desktops = computed<DesktopGroup[]>(() => {
    const max = Math.max(1, ...this.slots().map((s) => s.desktop));
    return Array.from({ length: max }, (_, i) => ({ desktop: i + 1, slots: this.slots().filter((s) => s.desktop === i + 1) }));
  });
  protected readonly desktopChoices = computed(() => Array.from({ length: this.desktops().length + 1 }, (_, i) => i + 1));

  protected greeting() {
    const h = new Date().getHours();
    return h < 12 ? 'Good morning' : h < 18 ? 'Good afternoon' : 'Good evening';
  }

  async ngOnInit() {
    this.liveCount.set(this.initialOpen());
    // A login: nothing is shown or said here. The chat greets the person when they open it.
    if (this.login()) this.bus.startLogin(this.profile().id, this.profile().name, this.recap());
    this.unlisten.push(
      await on<Progress>('restore-progress', (p) => this.progress() && this.progress.set(p)),
      await on<{ profileId: number }>('layout-changed', (e) => e.profileId === this.profile().id && this.loadSlots()),
      await on<{ profileId: number; open: number }>('live-status', (e) => e.profileId === this.profile().id && this.liveCount.set(e.open)),
    );
    await Promise.all([this.loadSlots(), this.loadChecks()]);
    if (this.autoOpen()) await this.open(false);
    if (this.login()) await this.brief();
  }

  ngOnDestroy() {
    this.unlisten.forEach((u) => u());
  }

  @HostListener('document:keydown', ['$event'])
  protected keys(e: KeyboardEvent) {
    const mod = e.metaKey || e.ctrlKey;
    if (!mod) return;
    const k = e.key.toLowerCase();
    if (k === 'u') { e.preventDefault(); this.openUpload(null); }
    if (k === 'o') { e.preventDefault(); this.open(false); }
    if (k === 's') { e.preventDefault(); this.save(); }
  }

  /** At login the agents run approved routines quietly; proposals wait for the chat. */
  private async brief() {
    try {
      this.bus.addBriefing(this.profile().id, await api.agentsLogin(this.profile().id));
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async loadSlots() {
    try {
      this.slots.set(await api.slots(this.profile().id));
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  async loadChecks() {
    try {
      this.checks.set(await api.checks(this.profile().id));
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async fix(c: Check) {
    if (!c.fix) return;
    this.fixing.set(c.id);
    try {
      this.checks.set(await api.runFix(c.fix, this.profile().id));
      const still = this.checks().find((x) => x.id === c.id);
      if (still?.ok) this.toasts.show('Done.', 'ok');
      else if (c.fix === 'accessibility') this.toasts.show('Turn GENIQ on in the list, then click Check again.');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    } finally {
      this.fixing.set(null);
    }
  }

  async open(replace: boolean) {
    if (this.progress()) return;
    this.confirmReplace.set(0);
    this.report.set(null);
    this.progress.set({ done: 0, total: this.slots().length, message: 'Starting Chrome' });
    try {
      const r = await api.openBrowsers(this.profile().id, replace);
      if (r.alreadyOpen > 0) {
        this.confirmReplace.set(r.alreadyOpen);
        this.liveCount.set(r.alreadyOpen);
      } else {
        this.report.set(r);
        this.liveCount.set(r.opened);
        if (r.opened === r.total && !r.notes.length && r.items.every((i) => i.ok)) {
          setTimeout(() => this.report() === r && this.report.set(null), 6000);
        }
      }
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    } finally {
      this.progress.set(null);
      this.loadChecks();
    }
  }

  protected async save() {
    try {
      const r = await api.saveLayout(this.profile().id);
      this.slots.set(r.slots);
      this.toasts.show(r.saved ? `Saved. ${r.slots.length} browsers will open just like this next time.` : 'No browsers are open, so your saved layout stays as it is.', r.saved ? 'ok' : 'info');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected async showNumbers() {
    try {
      const list = await api.listBrowsers(this.profile().id, true, false);
      this.liveCount.set(list.length);
      this.toasts.show(list.length ? `Look at your screens: each browser shows its number (1 to ${list.length}).` : 'No browsers are open.');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected openUpload(slot: number | null) {
    this.uploadSlot.set(slot);
    this.uploadOpen.set(true);
  }

  protected select(n: number) {
    this.selected.set(this.selected() === n ? null : n);
  }

  /** Slot position on the little screen, kept inside it even when the real window is on another display. */
  protected box(s: Slot) {
    const c = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v));
    const left = c(s.x, 0, 0.9);
    const top = c(s.y, 0, 0.9);
    const width = c(s.w, 0.1, 1 - left);
    const height = c(s.h, 0.1, 1 - top);
    const pad = 1.2; // % gap so neighbours don't touch
    return { left: left * 100 + pad / 2, top: top * 100 + pad / 2 + 3, width: width * 100 - pad, height: height * 100 - pad - 3 };
  }

  protected bg(thumb: string | null | undefined) {
    return thumb ? `url("${thumb}")` : null;
  }

  protected label(s: Slot) {
    if (s.thumb) return 'Image';
    const u = s.urls[0];
    if (!u) return 'Start page';
    try {
      return new URL(u).host || u;
    } catch {
      return u;
    }
  }

  protected addresses(s: Slot) {
    return s.urls.filter((u) => !u.includes('/view/')).join('\n');
  }

  private async persist(next: Slot[], keepSelected?: number) {
    try {
      const saved = await api.saveSlots(this.profile().id, next);
      this.slots.set(saved);
      if (keepSelected !== undefined) this.selected.set(keepSelected);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected setAddresses(s: Slot, text: string) {
    const images = s.urls.filter((u) => u.includes('/view/'));
    const urls = [...images, ...text.split(/\n+/).map((u) => u.trim()).filter(Boolean)];
    this.persist(this.slots().map((x) => (x.number === s.number ? { ...x, urls } : x)), s.number);
  }

  protected setDesktop(s: Slot, value: string) {
    const desktop = Number(value);
    this.persist(this.slots().map((x) => (x.number === s.number ? { ...x, desktop } : x)));
    this.selected.set(null);
  }

  protected removeImage(s: Slot) {
    const urls = s.urls.filter((u) => !u.includes('/view/'));
    this.persist(this.slots().map((x) => (x.number === s.number ? { ...x, urls, image: null, thumb: null } : x)), s.number);
  }

  protected removeSlot(s: Slot) {
    this.persist(this.slots().filter((x) => x.number !== s.number));
    this.selected.set(null);
  }

  protected addSlot(desktop: number) {
    const onDesk = this.slots().filter((s) => s.desktop === desktop);
    // re-tile the desktop: n browsers side by side
    const n = onDesk.length + 1;
    const tiled = [...onDesk.map((s) => ({ ...s })), { number: 999, desktop, x: 0, y: 0, w: 1, h: 1, urls: [], image: null } as Slot];
    tiled.forEach((s, i) => Object.assign(s, { x: i / n, y: 0, w: 1 / n, h: 1 }));
    const others = this.slots().filter((s) => s.desktop !== desktop);
    this.persist([...others, ...tiled]);
  }
}
