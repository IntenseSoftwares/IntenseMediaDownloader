# Downloads and Failed

Starting in **v4.2.0**, **Downloads** and History are unified into one **Downloads** activity page backed by the existing SQLite tables — there is **no separate History sidebar item**, and **no historical data is deleted**. **Failed** remains its own dedicated page.

## Sidebar Activity Layout

- **Downloads** — unified lifecycle views: **Active**, **Completed**, and **All** (plus **Sessions & Batches** for grouped Music & Video sessions, Social Media batches, and Bulk Import batches).
- **Failed** — unified attention page separating genuine failures from **Needs Review / Auth** items.

## Unified Activity Lifecycle

`activity.rs` projects jobs from every backend engine (`track_jobs`, `social_jobs`, `universal_jobs`, `direct_downloads`) into one normalized `ActivityJob` view with namespaced IDs (`music_video:*`, `social:*`, `universal:*`, `direct:*`, `m3u8:*`, `conversion:*`). There is no duplicate activity table.

| View | Included Statuses |
| :--- | :--- |
| **Active** | `pending`, `resolving`, `awaiting_review`, `awaiting_authorization`, `ready`, `running`, `downloading`, `converting`, `verifying`, `paused` |
| **Completed** | Successfully completed jobs only (`completed` — also reachable via `#history` shortcut) |
| **All** | All persistent activity records across Active, Completed, Skipped, Failed, and Cancelled |
| **Failed** page | Failed jobs, plus clearly separated **Needs Review / Auth** items requiring user action |

When a job finishes successfully, it automatically leaves **Active** and appears under **Completed** with its full output path, provider, and settings preserved. When it fails, it leaves **Active** and appears on **Failed** with diagnostics preserved.

## Filters

- **Providers:** `Spotify`, `YouTube Music`, `YouTube`, `Instagram`, `Threads`, `Facebook`, `Universal`, `Direct`, `M3U8`, `Conversion`.
- **Media categories:** `Music`, `Video`, `Image`, `Document`, `Archive`, `Other`.
- **Additional filters:** Contextual status, operation type, date range, and text search.

## Record Removal vs. File Deletion

- **Removing an activity record** (single, selected, or **Clear Completed**) removes only the SQLite record — it **never deletes files on disk**.
- **Clearing active records** never kills a running process without explicit cancellation (`clear_by_status` skips `resolving`, `verifying`, `ready`, `downloading`, `converting`, and `running`).
- **Deleting an actual file from disk** requires a separate explicit confirmation via the item's details/info action.

## Failed Page & Manual Review

- Use the **All / Failures / Needs Review / Auth** filter tabs.
- For **Needs Review / Needs Authorization**, click **Review** to pick an official Art Track, fallback candidate, or custom URL, or authorize download. Approving marks the job `ready` and immediately wakes `JobScheduler`.
- Expand **Diagnostics** to inspect per-stage status and error messages, then retry individually, selected, or all.

## Restart Recovery

On startup, `reconcile_interrupted_jobs` transitions orphaned `running` jobs to `paused` (retaining valid `.part` files), keeps review/authorization items held, never restarts completed items, and surfaces a recovery banner so eligible jobs can resume cleanly.

## Related Pages

- [Architecture](Architecture)
- [Database and Migrations](Database-and-Migrations)
- [Music & Video](Music-and-Video)
- [Troubleshooting](Troubleshooting)
