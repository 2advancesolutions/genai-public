import { Component, input } from '@angular/core';

/** The GENIQ mark: four browser panes (two per desktop), one holding an image. */
@Component({
  selector: 'dm-logo',
  template: `
    <svg [attr.width]="size()" [attr.height]="size()" viewBox="0 0 64 64" aria-hidden="true">
      <defs>
        <linearGradient [attr.id]="gid" x1="0" y1="0" x2="1" y2="1">
          <stop offset="0" stop-color="#8fb4ff" />
          <stop offset="1" stop-color="#3d6bff" />
        </linearGradient>
      </defs>
      <rect x="5.6" y="5.6" width="22.8" height="22.8" rx="5" fill="none" stroke="#fff" stroke-width="3.6" />
      <rect x="34" y="4" width="26" height="26" rx="6" [attr.fill]="'url(#' + gid + ')'" />
      <rect x="5.6" y="35.6" width="22.8" height="22.8" rx="5" fill="none" stroke="#fff" stroke-width="3.6" />
      <rect x="35.6" y="35.6" width="22.8" height="22.8" rx="5" fill="none" stroke="#fff" stroke-width="3.6" />
    </svg>
  `,
  styles: [':host { display: inline-flex; }'],
})
export class Logo {
  readonly size = input(22);
  protected readonly gid = 'dm-g-' + Math.random().toString(36).slice(2, 8);
}
