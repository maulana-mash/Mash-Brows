# Mash Brows Design System (`DESIGN.md`)

## Design Read
Reading this as: **Native desktop browser & multi-segment download workbench (`Operate` mode)** for **technical power users**, in a **Swiss-engineered utility** visual language, dial **`ENERGY 2 / RHYTHM 2 / MOTION 1`**.

## Explicit One-Line Decisions (`R-31`)
- **Palette (Slate-Ink + Deep Azure)**: Cool architectural slate surfaces (`#0c1017` dark / `#f8fafc` light) paired with one Deep Azure action accent (`#0369a1` solid, `#38bdf8` dark-surface ink) derived directly from the official Mash Brows geometric ribbon mark while guaranteeing `>= 5.0:1` WCAG AA contrast in both themes.
- **Typography (`IBM Plex Sans` + `IBM Plex Mono`)**: Self-hosted variable `IBM Plex Sans` and `IBM Plex Mono` give engineered legibility, native `tabular-nums` alignment for live download speeds/segments, and distinct character away from generic AI defaults (`Inter`, `Geist`, `Space Grotesk`).
- **Scale (3-Size Body Discipline)**: Body UI locks strictly to 3 sizes (`15px` section headings, `13.5px` primary controls/copy, `12px` secondary metadata below the fold), keeping all above-the-fold Start Page text `>= 13.5px` alongside the `28px` display `<h1>`.
- **Layout & Hierarchy (`Operate` Workbench)**: Internal views open immediately into functional search, active download queues, or settings with asymmetric hierarchy (featured workspace tools separated from quick links) and `1px` structural hairlines instead of nested card-in-card cages.
- **Iconography (`1.6px` Pure Inline SVG)**: Custom `16x16` inline SVGs (`aria-hidden="true"`, zero Unicode emojis) use a geometric compass-node mark for Copilot rather than generic AI sparkles.
- **Motion (`MOTION 1` Tactile Restraint)**: Interactions use `140ms-180ms` exponential ease-out (`cubic-bezier(0.16, 1, 0.3, 1)`) for drawer transitions and `scale(0.97)` press feedback, with zero endless pulses and accessible `prefers-reduced-motion` preservation of color/focus states.
