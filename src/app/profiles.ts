import { Component, OnInit, inject, output, signal } from '@angular/core';
import { api, errorText, Profile } from './api';
import { Logo } from './logo';
import { Toasts } from './toasts';

/** "Who's working?" — pick a profile, make a new one, or delete one. */
@Component({
  selector: 'dm-profiles',
  imports: [Logo],
  template: `
    <div class="picker">
      <div class="picker-inner">
        <dm-logo [size]="54" />
        <div class="stack" style="align-items: center; gap: 6px">
          <h1>Who's working?</h1>
          <p class="muted">Pick a profile. GENIQ opens its browsers right where you left them.</p>
        </div>

        @if (creating()) {
          <div class="panel form">
            <h2>New profile</h2>
            <label class="field">
              <span>Name</span>
              <input
                class="input"
                [value]="name()"
                (input)="name.set($any($event.target).value)"
                (keydown.enter)="create()"
                placeholder="e.g. Work, Studio, Sam"
                maxlength="40"
                autofocus
              />
            </label>
            <div class="field">
              <span>Role</span>
              <div class="segmented">
                <button [class.on]="role() === 'user'" (click)="role.set('user')">User</button>
                <button [class.on]="role() === 'admin'" (click)="role.set('admin')">Admin</button>
              </div>
            </div>
            <p class="small muted">It starts with 4 browsers: 2 on Desktop 1 and 2 on Desktop 2. You can change that after.</p>
            @if (error()) {
              <p class="error">{{ error() }}</p>
            }
            <div class="row" style="justify-content: flex-end">
              <button class="btn ghost" (click)="creating.set(false)">Cancel</button>
              <button class="btn primary" [disabled]="!name().trim()" (click)="create()">Create profile</button>
            </div>
          </div>
        } @else {
          <div class="profile-grid">
            @for (p of profiles(); track p.id) {
              <button class="card-btn" (click)="chosen.emit(p)" [attr.aria-label]="'Open ' + p.name">
                <span class="avatar lg" [class.user]="p.role !== 'admin'">{{ initial(p.name) }}</span>
                <span class="name">{{ p.name }}</span>
                <span class="badge" [class.admin]="p.role === 'admin'">{{ p.role }}</span>
                <span class="small muted">{{ p.browserCount }} browsers · {{ p.desktopCount }} desktops</span>
                <span class="small faint">{{ lastUsed(p) }}</span>
                @if (confirming() === p.id) {
                  <span class="corner row" style="gap: 4px" (click)="$event.stopPropagation()">
                    <span class="btn sm danger" (click)="remove(p)">Delete</span>
                    <span class="btn sm ghost" (click)="confirming.set(null)">Keep</span>
                  </span>
                } @else if (profiles().length > 1) {
                  <span class="corner btn sm ghost" title="Delete profile" (click)="$event.stopPropagation(); confirming.set(p.id)">✕</span>
                }
              </button>
            }
            <button class="card-btn new" (click)="startCreate()">
              <span class="plus">+</span>
              <span>New profile</span>
            </button>
          </div>
        }
      </div>
    </div>
  `,
})
export class Profiles implements OnInit {
  readonly chosen = output<Profile>();
  private readonly toasts = inject(Toasts);
  protected readonly profiles = signal<Profile[]>([]);
  protected readonly creating = signal(false);
  protected readonly name = signal('');
  protected readonly role = signal<'user' | 'admin'>('user');
  protected readonly error = signal('');
  protected readonly confirming = signal<number | null>(null);

  async ngOnInit() {
    await this.load();
  }

  private async load() {
    try {
      this.profiles.set(await api.profiles());
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  protected initial(name: string) {
    return (name.trim()[0] ?? '?').toUpperCase();
  }

  protected lastUsed(p: Profile) {
    if (!p.lastUsedAt) return 'Not used yet';
    const mins = Math.max(0, Math.round((Date.now() / 1000 - p.lastUsedAt) / 60));
    if (mins < 2) return 'Used just now';
    if (mins < 60) return `Used ${mins} minutes ago`;
    const hours = Math.round(mins / 60);
    if (hours < 24) return `Used ${hours} hour${hours === 1 ? '' : 's'} ago`;
    const days = Math.round(hours / 24);
    return `Used ${days} day${days === 1 ? '' : 's'} ago`;
  }

  protected startCreate() {
    this.name.set('');
    this.role.set('user');
    this.error.set('');
    this.creating.set(true);
  }

  protected async create() {
    if (!this.name().trim()) return;
    try {
      const p = await api.createProfile(this.name(), this.role());
      this.creating.set(false);
      await this.load();
      this.toasts.show(`Profile ${p.name} is ready.`, 'ok');
    } catch (e) {
      this.error.set(errorText(e));
    }
  }

  protected async remove(p: Profile) {
    try {
      await api.deleteProfile(p.id);
      this.confirming.set(null);
      await this.load();
      this.toasts.show(`Deleted ${p.name}.`);
    } catch (e) {
      this.confirming.set(null);
      this.toasts.show(errorText(e), 'bad');
    }
  }
}
