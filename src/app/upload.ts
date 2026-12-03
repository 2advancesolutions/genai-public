import { Component, HostListener, computed, inject, input, output, signal } from '@angular/core';
import { api, errorText, LiveBrowser, Profile, Slot } from './api';
import { Toasts } from './toasts';

interface Picked {
  name: string;
  dataUrl: string;
}

/**
 * Upload an image to a browser:
 * 1. choose or drop an image, 2. "You have 6 browsers open" — every browser flashes its number,
 * 3. pick one and the image fills it. When no browsers are open, pick a browser from the saved layout.
 */
@Component({
  selector: 'dm-upload',
  template: `
    <div class="scrim" (click)="close.emit()">
      <div class="dialog" role="dialog" aria-modal="true" aria-label="Upload an image" (click)="$event.stopPropagation()">
        <div class="dialog-head">
          <div class="grow">
            <h2>Put an image on a browser</h2>
            <p class="muted small">The image fills the whole browser window and comes back every time you open this profile.</p>
          </div>
          <button class="btn ghost sm" (click)="close.emit()" aria-label="Close">✕</button>
        </div>

        @if (done()) {
          <div class="done">
            <div class="tick">✓</div>
            <div class="say">{{ done() }}</div>
            <div class="row">
              <button class="btn" (click)="reset()">Upload another</button>
              <button class="btn primary" (click)="close.emit()">Done</button>
            </div>
          </div>
        } @else if (!file()) {
          <div
            class="drop"
            [class.over]="over()"
            (dragover)="$event.preventDefault(); over.set(true)"
            (dragleave)="over.set(false)"
            (drop)="drop($event)"
          >
            <div style="font-size: 30px">🖼️</div>
            <div class="say" style="font-size: 17px">Drop an image here</div>
            <div class="muted small">PNG, JPG, WebP or GIF</div>
            <label class="btn primary">
              Choose image
              <input type="file" accept="image/png,image/jpeg,image/webp,image/gif" hidden (change)="choose($event)" />
            </label>
          </div>
        } @else {
          <div class="preview">
            <img [src]="file()!.dataUrl" alt="" />
            <div class="grow">
              <div style="font-weight: 600">{{ file()!.name }}</div>
              <button class="btn ghost sm" style="padding-left: 0" (click)="reset()">Choose a different image</button>
            </div>
          </div>

          @if (loading()) {
            <div class="row muted"><span class="spinner"></span> Looking for your browsers…</div>
          } @else if (live().length > 0) {
            <div class="say">{{ headline() }}</div>
            <p class="muted small">Each browser is showing its number right now. Which one gets the image?</p>
            @for (group of liveGroups(); track group.label) {
              <div class="group-title">{{ group.label }}</div>
              <div class="pick-grid">
                @for (b of group.items; track b.windowId) {
                  <button class="pick" [class.working]="working() === b.number" [disabled]="working() !== null" (click)="applyLive(b)">
                    <span class="big">{{ b.number }}</span>
                    <span class="t">{{ b.title || 'Browser ' + b.number }}</span>
                    <span class="u">{{ host(b.url) }}</span>
                    @if (b.onCurrentDesktop) {
                      <span class="here badge ok">Here</span>
                    }
                    @if (working() === b.number) {
                      <span class="here"><span class="spinner"></span></span>
                    }
                  </button>
                }
              </div>
            }
          } @else {
            <div class="say">Your browsers aren't open right now</div>
            <p class="muted small">Pick a browser from your saved layout. It will show the image when your browsers open.</p>
            @for (group of slotGroups(); track group.label) {
              <div class="group-title">{{ group.label }}</div>
              <div class="pick-grid">
                @for (s of group.items; track s.number) {
                  <button class="pick" [class.working]="working() === s.number" [disabled]="working() !== null" (click)="applySlot(s.number)">
                    <span class="big">{{ s.number }}</span>
                    <span class="t">Browser {{ s.number }}</span>
                    <span class="u">{{ s.urls[0] ? host(s.urls[0]) : 'Empty' }}</span>
                  </button>
                }
              </div>
            }
          }
          @if (error()) {
            <p class="error" style="margin-top: 12px">{{ error() }}</p>
          }
        }
      </div>
    </div>
  `,
})
export class UploadDialog {
  readonly profile = input.required<Profile>();
  readonly slots = input<Slot[]>([]);
  /** When set, the image goes straight to this browser in the saved layout. */
  readonly presetSlot = input<number | null>(null);
  readonly close = output<void>();
  readonly applied = output<Slot[]>();

  private readonly toasts = inject(Toasts);
  protected readonly file = signal<Picked | null>(null);
  protected readonly live = signal<LiveBrowser[]>([]);
  protected readonly loading = signal(false);
  protected readonly working = signal<number | null>(null);
  protected readonly done = signal<string | null>(null);
  protected readonly error = signal('');
  protected readonly over = signal(false);

  protected readonly headline = computed(() => {
    const n = this.live().length;
    const desktops = new Set(this.live().map((b) => b.desktop).filter((d) => d !== null)).size;
    if (n === 1) return 'You have 1 browser open';
    return desktops > 1 ? `You have ${n} browsers open on ${desktops} desktops` : `You have ${n} browsers open`;
  });

  protected readonly liveGroups = computed(() => groupBy(this.live(), (b) => (b.desktop ? `Desktop ${b.desktop}` : 'Desktop unknown')));
  protected readonly slotGroups = computed(() => groupBy(this.slots(), (s) => `Desktop ${s.desktop}`));

  @HostListener('document:keydown.escape')
  protected escape() {
    this.close.emit();
  }

  protected host(url: string) {
    if (!url) return '';
    if (url.startsWith('file:')) return url.includes('/view/') ? 'Your image' : 'Start page';
    try {
      return new URL(url).host || url;
    } catch {
      return url;
    }
  }

  protected reset() {
    this.file.set(null);
    this.done.set(null);
    this.error.set('');
    this.live.set([]);
  }

  protected choose(e: Event) {
    const f = (e.target as HTMLInputElement).files?.[0];
    if (f) this.read(f);
  }

  protected drop(e: DragEvent) {
    e.preventDefault();
    this.over.set(false);
    const f = e.dataTransfer?.files?.[0];
    if (f) this.read(f);
  }

  private read(f: File) {
    if (!/^image\/(png|jpeg|webp|gif)$/.test(f.type)) {
      this.toasts.show('Use a PNG, JPG, WebP or GIF image.', 'bad');
      return;
    }
    if (f.size > 60 * 1024 * 1024) {
      this.toasts.show('That image is larger than 60 MB.', 'bad');
      return;
    }
    const reader = new FileReader();
    reader.onload = () => {
      this.file.set({ name: f.name, dataUrl: String(reader.result) });
      this.afterPick();
    };
    reader.readAsDataURL(f);
  }

  private async afterPick() {
    const preset = this.presetSlot();
    if (preset !== null) {
      await this.applySlot(preset);
      return;
    }
    this.loading.set(true);
    try {
      this.live.set(await api.listBrowsers(this.profile().id, true, true));
    } catch (e) {
      this.error.set(errorText(e));
    } finally {
      this.loading.set(false);
    }
  }

  protected applyLive(b: LiveBrowser) {
    return this.apply(b.number, { windowId: b.windowId });
  }

  protected applySlot(n: number) {
    return this.apply(n, { slotNumber: n });
  }

  private async apply(n: number, target: { windowId?: number; slotNumber?: number }) {
    const f = this.file();
    if (!f) return;
    this.working.set(n);
    this.error.set('');
    try {
      const r = await api.applyImage({ profileId: this.profile().id, fileName: f.name, dataBase64: f.dataUrl, ...target });
      this.done.set(r.message);
      this.applied.emit(r.slots);
    } catch (e) {
      this.error.set(errorText(e));
    } finally {
      this.working.set(null);
    }
  }
}

function groupBy<T>(items: T[], label: (t: T) => string) {
  const groups: { label: string; items: T[] }[] = [];
  for (const it of items) {
    const l = label(it);
    let g = groups.find((x) => x.label === l);
    if (!g) groups.push((g = { label: l, items: [] }));
    g.items.push(it);
  }
  return groups;
}
