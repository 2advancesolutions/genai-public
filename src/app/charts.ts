// Small chart components for the Learning screen. One color per job:
// a single series uses blue (slot 1); the vector map uses three validated slots
// (blue, orange, aqua) for its three groups; amounts on the heatmap use one blue ramp.
import { Component, computed, input, output, signal } from '@angular/core';
import { MapPoint, VectorMap } from './api';
import { hourLabel } from './format';

interface Tip {
  x: number;
  y: number;
  title: string;
  body: string;
}

const tipTemplate = `
  @if (tip(); as t) {
    <div class="tip" [style.left.px]="t.x" [style.top.px]="t.y">
      <div class="tip-title">{{ t.title }}</div>
      @if (t.body) { <div class="tip-body">{{ t.body }}</div> }
    </div>
  }
`;

function place(e: MouseEvent, host: HTMLElement): { x: number; y: number } {
  const r = host.getBoundingClientRect();
  return { x: Math.min(e.clientX - r.left + 14, r.width - 200), y: e.clientY - r.top + 14 };
}

// ---------- ranked bars ----------

export interface BarRow {
  label: string;
  value: number;
  note?: string;
}

@Component({
  selector: 'dm-bars',
  template: `
    <div class="bars" #host>
      @for (r of rows(); track r.label) {
        <div class="bar-row" (mousemove)="show($event, host, r)" (mouseleave)="tip.set(null)">
          <span class="bar-label">{{ r.label }}</span>
          <span class="bar-track"><i [style.width.%]="(100 * r.value) / max()"></i></span>
          <span class="bar-value">{{ fmt()(r.value) }}</span>
        </div>
      } @empty {
        <p class="empty-note">{{ empty() }}</p>
      }
      ${tipTemplate}
    </div>
  `,
})
export class Bars {
  readonly rows = input<BarRow[]>([]);
  readonly fmt = input<(v: number) => string>((v) => String(Math.round(v)));
  readonly empty = input('No data yet.');
  protected readonly tip = signal<Tip | null>(null);
  protected readonly max = computed(() => Math.max(1e-9, ...this.rows().map((r) => r.value)));
  protected show(e: MouseEvent, host: HTMLElement, r: BarRow) {
    this.tip.set({ ...place(e, host), title: `${r.label}: ${this.fmt()(r.value)}`, body: r.note ?? '' });
  }
}

// ---------- week × hour heatmap ----------

const DAYS = ['Sun', 'Mon', 'Tue', 'Wed', 'Thu', 'Fri', 'Sat'];

@Component({
  selector: 'dm-heat',
  template: `
    <div class="heat" #host>
      <div class="heat-grid">
        <span></span>
        @for (h of hours; track h) {
          <span class="heat-hour">{{ h % 6 === 0 ? short(h) : '' }}</span>
        }
        @for (row of grid(); track $index; let d = $index) {
          <span class="heat-day">{{ days[d] }}</span>
          @for (v of row; track $index; let h = $index) {
            <span
              class="heat-cell"
              [style.background]="color(v)"
              (mousemove)="show($event, host, d, h, v)"
              (mouseleave)="tip.set(null)"
            ></span>
          }
        }
      </div>
      <div class="heat-legend">
        <span>less</span><i class="heat-scale"></i><span>more</span>
        <span class="grow"></span>
        <span>{{ caption() }}</span>
      </div>
      ${tipTemplate}
    </div>
  `,
})
export class Heatmap {
  readonly grid = input<number[][]>([]);
  readonly fmt = input<(v: number) => string>((v) => String(v));
  readonly caption = input('');
  protected readonly days = DAYS;
  protected readonly hours = Array.from({ length: 24 }, (_, i) => i);
  protected readonly tip = signal<Tip | null>(null);
  private readonly max = computed(() => Math.max(1e-9, ...this.grid().flat()));
  protected short(h: number) {
    return hourLabel(h).replace(' ', '').toLowerCase();
  }
  protected color(v: number) {
    if (!v) return '#181818';
    const a = 0.16 + 0.84 * Math.pow(v / this.max(), 0.6);
    return `rgba(51, 140, 237, ${a.toFixed(3)})`;
  }
  protected show(e: MouseEvent, host: HTMLElement, d: number, h: number, v: number) {
    this.tip.set({ ...place(e, host), title: `${DAYS[d]} · ${hourLabel(h)}`, body: v ? this.fmt()(v) : 'nothing yet' });
  }
}

// ---------- columns over time ----------

export interface Column {
  label: string;
  value: number | null;
  note?: string;
}

@Component({
  selector: 'dm-cols',
  template: `
    <div class="cols" #host>
      <div class="cols-plot">
        @for (c of items(); track c.label) {
          <div class="col" (mousemove)="show($event, host, c)" (mouseleave)="tip.set(null)">
            <i [class.none]="c.value === null || c.value === 0" [style.height.%]="c.value ? Math.max(3, (100 * c.value) / max()) : 3"></i>
          </div>
        }
      </div>
      <div class="cols-axis">
        @for (c of items(); track c.label; let i = $index) {
          <span>{{ i % 2 === 0 || items().length <= 8 ? c.label : '' }}</span>
        }
      </div>
      ${tipTemplate}
    </div>
  `,
})
export class Columns {
  readonly items = input<Column[]>([]);
  readonly fmt = input<(v: number) => string>((v) => String(Math.round(v)));
  /** Fixed top of the scale (e.g. 1 for percentages); otherwise the largest value. */
  readonly top = input<number | null>(null);
  protected readonly Math = Math;
  protected readonly tip = signal<Tip | null>(null);
  protected readonly max = computed(() => this.top() ?? Math.max(1e-9, ...this.items().map((c) => c.value ?? 0)));
  protected show(e: MouseEvent, host: HTMLElement, c: Column) {
    this.tip.set({ ...place(e, host), title: c.label, body: (c.value === null ? 'no data' : this.fmt()(c.value)) + (c.note ? ` · ${c.note}` : '') });
  }
}

// ---------- progress ring ----------

@Component({
  selector: 'dm-ring',
  template: `
    <div class="ring" [style.width.px]="size()" [style.height.px]="size()">
      <svg [attr.viewBox]="'0 0 ' + size() + ' ' + size()">
        <circle [attr.cx]="size() / 2" [attr.cy]="size() / 2" [attr.r]="r()" class="ring-track" [attr.stroke-width]="stroke()" />
        <circle
          [attr.cx]="size() / 2" [attr.cy]="size() / 2" [attr.r]="r()" class="ring-value" [attr.stroke-width]="stroke()"
          [attr.stroke-dasharray]="circ()" [attr.stroke-dashoffset]="circ() * (1 - clamp())"
          [attr.transform]="'rotate(-90 ' + size() / 2 + ' ' + size() / 2 + ')'"
        />
      </svg>
      <div class="ring-center"><ng-content /></div>
    </div>
  `,
})
export class Ring {
  readonly value = input(0);
  readonly size = input(64);
  readonly stroke = input(6);
  protected readonly r = computed(() => (this.size() - this.stroke()) / 2);
  protected readonly circ = computed(() => 2 * Math.PI * this.r());
  protected readonly clamp = computed(() => Math.max(0, Math.min(1, this.value())));
}

// ---------- the vector map ----------

export const GROUPS = [
  { key: 'browsing', label: 'Browsing', kinds: ['site', 'page'], color: '#338ced' },
  { key: 'sessions', label: 'Sessions', kinds: ['session'], color: '#e76624' },
  { key: 'learned', label: 'Learned', kinds: ['habit', 'fact'], color: '#00a888' },
];

export function groupOf(kind: string) {
  return GROUPS.find((g) => g.kinds.includes(kind)) ?? GROUPS[0];
}

const W = 1000;
const H = 560;
const PAD = 44;

@Component({
  selector: 'dm-vmap',
  template: `
    <div class="vmap" #host>
      <svg [attr.viewBox]="'0 0 ' + W + ' ' + H" class="vmap-svg" role="img" aria-label="Map of this person's memories">
        <defs>
          <radialGradient id="vmap-glow" cx="50%" cy="45%" r="65%">
            <stop offset="0" stop-color="#1b2140" />
            <stop offset="1" stop-color="#0c0d12" />
          </radialGradient>
        </defs>
        <rect x="0" y="0" [attr.width]="W" [attr.height]="H" fill="url(#vmap-glow)" rx="14" />
        @for (g of gridLines; track g) {
          <line [attr.x1]="sx(g)" [attr.x2]="sx(g)" [attr.y1]="PAD / 2" [attr.y2]="H - PAD / 2" class="vmap-grid" [class.axis]="g === 0" />
          <line [attr.y1]="sy(g)" [attr.y2]="sy(g)" [attr.x1]="PAD / 2" [attr.x2]="W - PAD / 2" class="vmap-grid" [class.axis]="g === 0" />
        }
        @if (selected(); as s) {
          @for (n of s.neighbors; track n[0]) {
            @if (byId().get(n[0]); as p) {
              <line [attr.x1]="sx(s.x)" [attr.y1]="sy(s.y)" [attr.x2]="sx(p.x)" [attr.y2]="sy(p.y)" class="vmap-link" [style.opacity]="0.25 + 0.75 * n[1]" />
            }
          }
        }
        @for (p of drawOrder(); track p.id; let i = $index) {
          <g class="vmap-pt" [class.dim]="!!selected() && selected()!.id !== p.id && !isNeighbor(p.id)" [style.animation-delay.ms]="Math.min(i * 6, 900)">
            <circle [attr.cx]="sx(p.x)" [attr.cy]="sy(p.y)" [attr.r]="radius(p)" [attr.fill]="colorOf(p)" class="vmap-dot" [class.sel]="selected()?.id === p.id" />
            <circle
              [attr.cx]="sx(p.x)" [attr.cy]="sy(p.y)" [attr.r]="radius(p) + 7" class="vmap-hit"
              (mousemove)="hover($event, host, p)" (mouseleave)="tip.set(null)" (click)="pick(p)"
            />
          </g>
        }
        @for (c of map().clusters; track c.id) {
          <text [attr.x]="sx(c.x)" [attr.y]="sy(c.y) - 18" class="vmap-cluster" text-anchor="middle">{{ c.label }}</text>
        }
      </svg>
      ${tipTemplate}
    </div>
  `,
})
export class VectorMapView {
  readonly map = input.required<VectorMap>();
  readonly hidden = input<string[]>([]);
  readonly selectedId = input<number | null>(null);
  readonly picked = output<MapPoint | null>();

  protected readonly W = W;
  protected readonly H = H;
  protected readonly PAD = PAD;
  protected readonly Math = Math;
  protected readonly gridLines = [-1, -0.5, 0, 0.5, 1];
  protected readonly tip = signal<Tip | null>(null);

  protected readonly byId = computed(() => new Map(this.map().points.map((p) => [p.id, p])));
  protected readonly visible = computed(() => this.map().points.filter((p) => !this.hidden().includes(groupOf(p.kind).key)));
  /** Big dots first, so small ones stay on top and clickable. */
  protected readonly drawOrder = computed(() => [...this.visible()].sort((a, b) => b.weight - a.weight));
  private readonly maxW = computed(() => Math.max(1, ...this.map().points.map((p) => p.weight)));
  protected readonly selected = computed(() => (this.selectedId() === null ? null : this.byId().get(this.selectedId()!) ?? null));

  protected sx(x: number) {
    return PAD + ((x + 1) / 2) * (W - PAD * 2);
  }
  protected sy(y: number) {
    return H - PAD - ((y + 1) / 2) * (H - PAD * 2);
  }
  protected radius(p: MapPoint) {
    return 4 + Math.sqrt(p.weight / this.maxW()) * 9;
  }
  protected colorOf(p: MapPoint) {
    return groupOf(p.kind).color;
  }
  protected isNeighbor(id: number) {
    return !!this.selected()?.neighbors.some((n) => n[0] === id);
  }
  protected hover(e: MouseEvent, host: HTMLElement, p: MapPoint) {
    const r = host.getBoundingClientRect();
    this.tip.set({
      x: Math.min(e.clientX - r.left + 14, r.width - 260),
      y: e.clientY - r.top + 14,
      title: `${p.label}`,
      body: `${groupOf(p.kind).label} · ${p.kind}\n${p.text.length > 140 ? p.text.slice(0, 140) + '…' : p.text}`,
    });
  }
  protected pick(p: MapPoint) {
    this.picked.emit(this.selected()?.id === p.id ? null : p);
  }
}
