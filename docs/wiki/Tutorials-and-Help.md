# Tutorials and Help

Intense Media Downloader ships with a deterministic, **top-to-bottom guided tutorial system** implemented in `src/lib/tutorials.ts` and `src/components/TutorialOverlay.svelte`.

## Design Principles (v4.2.0)

- **Strict visual order:** Every page tutorial follows the actual on-screen layout from top to bottom (heading & description → primary controls → secondary options → preview/results → filters & selection → settings → actions → progress/queue → advanced options), never jumping erratically up and down.
- **Container-aware scrolling:** Before displaying each step, `TutorialOverlay` measures the target element's position relative to its scrollable container, scrolls smoothly with `HEADER_CLEARANCE = 24` px (respecting `prefers-reduced-motion`), and avoids fixed headers.
- **Non-overlapping tooltips:** Evaluates candidate tooltip positions so the callout avoids covering the highlighted element unnecessarily.
- **Graceful missing-element handling:** If a target selector is currently hidden or unavailable (for example, conditional controls or optional features), steps either fall back to `fallbackTarget` or skip/explain (`whenMissing: 'skip' | 'explain'`) without freezing the app.
- **Complete page coverage:** Every page walkthrough covers main controls, secondary inputs, filters, selection actions, settings, status indicators, error handling, and advanced controls rather than a handful of introductory tips.

## Full Application Tour (10 Sections)

Matches sidebar order exactly (no separate History page):

1. **Music & Video**
2. **Bulk Import**
3. **Social Media**
4. **Universal Downloader**
5. **Converter**
6. **M3U8 & Direct**
7. **Downloads** (Active, Completed, All, and Sessions & Batches)
8. **Failed** (Failures vs. Needs Review / Auth)
9. **Music Library**
10. **Settings** (including all 15 Settings subsections in sidebar order)

## Controls & Persistence

Available controls on every tutorial:

- **Start** (from welcome modal, page header **Tutorial** button, or **Settings → Tutorials & Help**)
- **Back** / **Next**
- **Skip** (skips welcome prompt or advances cleanly)
- **Exit** (closes overlay immediately)
- **Restart** (via **Settings → Tutorials & Help**)

Completion state persists in SQLite (`tutorial_state` table, single row `id = 1`):

- `first_run_completed`
- `initial_tutorial_choice`
- `full_tutorial_completed`
- `completed_tutorials_json` (JSON list of completed page IDs)
- `last_tutorial_version` (`6.0.0`)

## Related Pages

- [Installation and First Launch](Installation-and-First-Launch)
- [Settings](Settings)
- [Database and Migrations](Database-and-Migrations)
