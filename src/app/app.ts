import { Component, OnInit, inject, signal } from '@angular/core';
import { api, AppInfo, errorText, Profile, Recap } from './api';
import { BrainIcon } from './brain-icon';
import { Chat } from './chat';
import { Diagram } from './diagram';
import { Home } from './home';
import { Learning } from './learning';
import { Logo } from './logo';
import { Profiles } from './profiles';
import { Toasts } from './toasts';

type View = 'loading' | 'profiles' | 'home' | 'learning' | 'diagram';

@Component({
  selector: 'app-root',
  imports: [BrainIcon, Chat, Diagram, Home, Learning, Logo, Profiles],
  template: `
    <header class="titlebar" [class.windows]="info()?.os === 'windows'" data-tauri-drag-region>
      <div class="brand" data-tauri-drag-region><dm-logo [size]="20" /><span class="wordmark">GENIQ</span></div>
      <nav class="nav" aria-label="Main">
        <button class="nav-link" [class.on]="view() === 'home' || view() === 'profiles'" (click)="goHome()">Home</button>
        <button class="nav-link learn-link" [class.on]="view() === 'learning'" (click)="go('learning')">
          <dm-brain [size]="17" [glow]="view() === 'learning'" /> Learning
        </button>
        <button class="nav-link learn-link" [class.on]="view() === 'diagram'" (click)="go('diagram')">
          <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <rect x="3" y="3" width="7" height="6" rx="1.5" /><rect x="14" y="3" width="7" height="6" rx="1.5" /><rect x="8.5" y="15" width="7" height="6" rx="1.5" />
            <path d="M6.5 9v2.5a1.5 1.5 0 0 0 1.5 1.5h8a1.5 1.5 0 0 0 1.5-1.5V9M12 13v2" />
          </svg>
          Diagram
        </button>
      </nav>
      <span class="grow" data-tauri-drag-region></span>
      <button class="btn ghost sm" (click)="toggleVoice()" [title]="voice() ? 'Voice is on' : 'Voice is off'">
        {{ voice() ? '🔊 Voice on' : '🔈 Voice off' }}
      </button>
      @if (profile(); as p) {
        <button class="chip" (click)="switchProfile()" title="Switch profile">
          <span class="avatar" [class.user]="p.role !== 'admin'">{{ p.name[0].toUpperCase() }}</span>
          {{ p.name }}
          <span class="faint">⇄</span>
        </button>
      }
    </header>

    <main class="page">
      @switch (view()) {
        @case ('profiles') {
          <dm-profiles (chosen)="choose($event)" />
        }
        @case ('home') {
          @if (profile(); as p) {
            <dm-home [profile]="p" [info]="info()" [autoOpen]="autoOpen()" [initialOpen]="openAtStart()" [recap]="recap()" [login]="login()" />
          }
        }
        @case ('learning') {
          <dm-learning />
        }
        @case ('diagram') {
          <dm-diagram />
        }
      }
    </main>

    <dm-chat [speakAnswers]="voice()" />

    <div class="toasts" aria-live="polite">
      @for (t of toasts.list(); track t.id) {
        <div class="toast" [class.bad]="t.kind === 'bad'" [class.ok]="t.kind === 'ok'">{{ t.text }}</div>
      }
    </div>
  `,
})
export class App implements OnInit {
  protected readonly toasts = inject(Toasts);
  protected readonly view = signal<View>('loading');
  protected readonly profile = signal<Profile | null>(null);
  protected readonly info = signal<AppInfo | null>(null);
  protected readonly voice = signal(true);
  protected readonly autoOpen = signal(false);
  protected readonly openAtStart = signal(0);
  protected readonly recap = signal<Recap | null>(null);
  protected readonly login = signal(false);

  async ngOnInit() {
    try {
      const info = await api.appInfo();
      this.info.set(info);
      this.voice.set(info.voice);
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
    this.view.set('profiles');
  }

  protected async choose(p: Profile) {
    try {
      const sel = await api.selectProfile(p.id);
      this.profile.set(sel.profile);
      this.openAtStart.set(sel.browsersOpen);
      this.recap.set(sel.recap);
      // Picking a profile is a login: open its browsers (unless open) and let the agents brief.
      this.autoOpen.set(sel.browsersOpen === 0);
      this.login.set(true);
      this.view.set('home');
    } catch (e) {
      this.toasts.show(errorText(e), 'bad');
    }
  }

  private leaveHome() {
    // Coming back to Home later shouldn't reopen browsers, repeat the welcome or brief again.
    this.autoOpen.set(false);
    this.recap.set(null);
    this.login.set(false);
  }

  protected go(v: View) {
    if (this.view() === 'home') this.leaveHome();
    this.view.set(v);
  }

  protected goHome() {
    this.leaveHome();
    this.view.set(this.profile() ? 'home' : 'profiles');
  }

  protected switchProfile() {
    this.leaveHome();
    this.profile.set(null);
    this.view.set('profiles');
  }

  protected async toggleVoice() {
    const next = !this.voice();
    this.voice.set(next);
    await api.setVoice(next);
    this.toasts.show(next ? 'GENIQ will talk to you.' : 'GENIQ will stay quiet.');
  }
}
