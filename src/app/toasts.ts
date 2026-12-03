import { Injectable, signal } from '@angular/core';

export interface Toast {
  id: number;
  text: string;
  kind: 'info' | 'ok' | 'bad';
}

/** Short messages at the bottom of the window. */
@Injectable({ providedIn: 'root' })
export class Toasts {
  readonly list = signal<Toast[]>([]);
  private next = 1;

  show(text: string, kind: Toast['kind'] = 'info', ms = 4200): void {
    const id = this.next++;
    this.list.update((l) => [...l.slice(-2), { id, text, kind }]);
    setTimeout(() => this.list.update((l) => l.filter((t) => t.id !== id)), ms);
  }
}
