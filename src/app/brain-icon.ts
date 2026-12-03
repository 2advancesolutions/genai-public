import { Component, input } from '@angular/core';

/** A brain drawn as two hemispheres, with a violet-to-blue gradient stroke and an optional glow. */
@Component({
  selector: 'dm-brain',
  template: `
    <svg [attr.width]="size()" [attr.height]="size()" viewBox="0 0 24 24" fill="none" aria-hidden="true" [class.glow]="glow()">
      <defs>
        <linearGradient [attr.id]="gid" x1="3" y1="3" x2="21" y2="21" gradientUnits="userSpaceOnUse">
          <stop offset="0" stop-color="#b79bff" />
          <stop offset="0.55" stop-color="#7c8cff" />
          <stop offset="1" stop-color="#4fb3ff" />
        </linearGradient>
      </defs>
      <g [attr.stroke]="'url(#' + gid + ')'" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round">
        <path d="M11.6 4.6C10.5 3 8 2.8 6.8 4.3 5.2 4.2 3.9 5.6 4.1 7.2 2.7 8 2.3 9.9 3.3 11.2c-1 1.3-.6 3.2.9 4 0 1.7 1.4 3 3 2.8 1.2 1.6 3.6 1.6 4.4 0" />
        <path d="M12.4 4.6c1.1-1.6 3.6-1.8 4.8-.3 1.6-.1 2.9 1.3 2.7 2.9 1.4.8 1.8 2.7.8 4 1 1.3.6 3.2-.9 4 0 1.7-1.4 3-3 2.8-1.2 1.6-3.6 1.6-4.4 0" />
        <path d="M12 4.8v14" />
        <path d="M8.2 7.9c1 .1 1.9.9 2 1.9" />
        <path d="M15.8 7.9c-1 .1-1.9.9-2 1.9" />
        <path d="M6.6 12.6c1.1-.6 2.6-.3 3.3.8" />
        <path d="M17.4 12.6c-1.1-.6-2.6-.3-3.3.8" />
        <path d="M8.8 16.1c.6-.4 1.5-.4 2 .1" />
        <path d="M15.2 16.1c-.6-.4-1.5-.4-2 .1" />
      </g>
    </svg>
  `,
  styles: [
    `:host { display: inline-flex; }
     svg.glow { filter: drop-shadow(0 0 6px rgba(140, 130, 255, 0.55)) drop-shadow(0 0 14px rgba(79, 179, 255, 0.25)); }`,
  ],
})
export class BrainIcon {
  readonly size = input(18);
  readonly glow = input(false);
  protected readonly gid = 'dm-brain-' + Math.random().toString(36).slice(2, 8);
}
