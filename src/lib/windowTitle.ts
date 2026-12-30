import { jobOverallStatus } from './format';
import type { ActivityJob, DirectDownloadJob, TrackJob } from './types';

export const APP_TITLE = 'Intense Media Downloader';

export interface ActivityCounts {
  trackTotal: number;
  trackRunning: number;
  trackReady: number;
  trackPending: number;
  trackAwaitingApproval: number;
  trackPaused: number;
  trackCompleted: number;
  trackFailed: number;
  trackCancelled: number;
  directRunning: number;
  directPending: number;
  activeDownloading: number;
  batchRunning: number;
  batchTotal: number;
}

export interface BatchSnapshot {
  wasActive: boolean;
  sessionIds: Set<string>;
  directIds: Set<string>;
  completedWhileBackground: boolean;
  lastCompletedCount: number;
  lastBatchTotal: number;
}

export function createEmptyBatchSnapshot(): BatchSnapshot {
  return {
    wasActive: false,
    sessionIds: new Set(),
    directIds: new Set(),
    completedWhileBackground: false,
    lastCompletedCount: 0,
    lastBatchTotal: 0,
  };
}

/**
 * Compute deduplicated activity counts across track jobs and direct/HLS downloads.
 * Pending, failed, cancelled, paused, and awaiting-approval items are NEVER counted as downloading.
 */
export function computeActivityCounts(
  jobs: TrackJob[],
  directDownloads: DirectDownloadJob[],
): ActivityCounts {
  const seenTrack = new Set<string>();
  const seenDirect = new Set<string>();
  const activeSessionIds = new Set<string>();

  let trackRunning = 0;
  let trackReady = 0;
  let trackPending = 0;
  let trackAwaitingApproval = 0;
  let trackPaused = 0;
  let trackCompleted = 0;
  let trackFailed = 0;
  let trackCancelled = 0;

  for (const j of jobs) {
    if (seenTrack.has(j.job_id)) continue;
    seenTrack.add(j.job_id);
    const st = jobOverallStatus(j);
    switch (st) {
      case 'running':
        trackRunning++;
        activeSessionIds.add(j.session_id);
        break;
      case 'ready':
        trackReady++;
        activeSessionIds.add(j.session_id);
        break;
      case 'pending':
        trackPending++;
        break;
      case 'needs_review':
      case 'needs_authorization':
        trackAwaitingApproval++;
        break;
      case 'paused':
        trackPaused++;
        break;
      case 'completed':
      case 'skipped':
        trackCompleted++;
        break;
      case 'failed':
        trackFailed++;
        break;
      case 'cancelled':
        trackCancelled++;
        break;
    }
  }

  let directRunning = 0;
  let directPending = 0;
  for (const d of directDownloads) {
    if (seenDirect.has(d.id)) continue;
    seenDirect.add(d.id);
    if (d.status === 'downloading' || d.status === 'inspecting') {
      directRunning++;
    } else if (d.status === 'pending') {
      directPending++;
    }
  }

  // Batch denominator includes ONLY deduplicated jobs belonging to active sessions
  // (running + ready + completed/skipped within those active sessions) plus active direct downloads.
  // Historical sessions, pending-unstarted items, failed, cancelled, and awaiting-approval items
  // are excluded from active download progress counts.
  let batchTotal = 0;
  if (activeSessionIds.size > 0) {
    seenTrack.clear();
    for (const j of jobs) {
      if (seenTrack.has(j.job_id)) continue;
      seenTrack.add(j.job_id);
      if (!activeSessionIds.has(j.session_id)) continue;
      const st = jobOverallStatus(j);
      if (st === 'running' || st === 'ready' || st === 'completed' || st === 'skipped') {
        batchTotal++;
      }
    }
  }
  const activeDirectBatch = directRunning + directPending;
  batchTotal += activeDirectBatch;

  const activeDownloading = trackRunning + directRunning;
  return {
    trackTotal: seenTrack.size || jobs.length,
    trackRunning,
    trackReady,
    trackPending,
    trackAwaitingApproval,
    trackPaused,
    trackCompleted,
    trackFailed,
    trackCancelled,
    directRunning,
    directPending,
    activeDownloading,
    batchRunning: activeDownloading,
    batchTotal,
  };
}

/**
 * Single authoritative window-title formatter.
 * Reconciles active batch membership strictly against currently existing jobs and direct downloads
 * so deleted or historical records can never produce ghost denominators (like `0/8 downloading`).
 */
export function resolveWindowTitle(
  jobs: TrackJob[],
  directDownloads: DirectDownloadJob[],
  inForeground: boolean,
  snapshot: BatchSnapshot,
): { title: string; counts: ActivityCounts } {
  const counts = computeActivityCounts(jobs, directDownloads);
  const existingSessionIds = new Set(jobs.map((j) => j.session_id));
  const existingDirectIds = new Set(directDownloads.map((d) => d.id));

  // Prune any session/direct IDs that no longer exist (cleared/deleted).
  for (const sid of Array.from(snapshot.sessionIds)) {
    if (!existingSessionIds.has(sid)) snapshot.sessionIds.delete(sid);
  }
  for (const did of Array.from(snapshot.directIds)) {
    if (!existingDirectIds.has(did)) snapshot.directIds.delete(did);
  }

  const batchActive = counts.activeDownloading > 0;

  if (batchActive) {
    if (!snapshot.wasActive) {
      snapshot.sessionIds.clear();
      snapshot.directIds.clear();
    }
    snapshot.wasActive = true;
    snapshot.completedWhileBackground = false;

    for (const j of jobs) {
      const st = jobOverallStatus(j);
      if (st === 'running' || st === 'ready') {
        snapshot.sessionIds.add(j.session_id);
      }
    }
    for (const d of directDownloads) {
      if (d.status === 'downloading' || d.status === 'inspecting' || d.status === 'pending') {
        snapshot.directIds.add(d.id);
      }
    }

    const total = Math.max(counts.activeDownloading, counts.batchTotal);
    const title = `${APP_TITLE} — ${counts.activeDownloading}/${total} downloading`;
    return { title, counts };
  }

  // If a previously running batch has now finished:
  if (snapshot.wasActive) {
    // Wait until no jobs in tracked active sessions are still `ready` (waiting on slot) before declaring batch done.
    const stillReadyInBatch = jobs.some(
      (j) => snapshot.sessionIds.has(j.session_id) && jobOverallStatus(j) === 'ready',
    );
    if (stillReadyInBatch) {
      let readyBatchTotal = 0;
      const seen = new Set<string>();
      for (const j of jobs) {
        if (seen.has(j.job_id) || !snapshot.sessionIds.has(j.session_id)) continue;
        seen.add(j.job_id);
        const st = jobOverallStatus(j);
        if (st === 'running' || st === 'ready' || st === 'completed' || st === 'skipped') {
          readyBatchTotal++;
        }
      }
      snapshot.lastBatchTotal = readyBatchTotal;
      return { title: APP_TITLE, counts };
    }

    const seenTrack = new Set<string>();
    let batchCompleted = 0;
    let batchTotal = 0;
    for (const j of jobs) {
      if (seenTrack.has(j.job_id) || !snapshot.sessionIds.has(j.session_id)) continue;
      seenTrack.add(j.job_id);
      const st = jobOverallStatus(j);
      batchTotal++;
      if (st === 'completed' || st === 'skipped') batchCompleted++;
    }
    const seenDirect = new Set<string>();
    for (const d of directDownloads) {
      if (seenDirect.has(d.id) || !snapshot.directIds.has(d.id)) continue;
      seenDirect.add(d.id);
      batchTotal++;
      if (d.status === 'completed') batchCompleted++;
    }

    snapshot.wasActive = false;
    snapshot.sessionIds.clear();
    snapshot.directIds.clear();

    if (batchCompleted > 0 && !inForeground) {
      snapshot.completedWhileBackground = true;
      snapshot.lastCompletedCount = batchCompleted;
      snapshot.lastBatchTotal = batchTotal;
    } else {
      snapshot.completedWhileBackground = false;
      snapshot.lastCompletedCount = 0;
      snapshot.lastBatchTotal = 0;
    }
  }

  if (inForeground) {
    snapshot.completedWhileBackground = false;
    return { title: APP_TITLE, counts };
  }

  if (snapshot.completedWhileBackground && snapshot.lastCompletedCount > 0) {
    const label =
      snapshot.lastBatchTotal > 0
        ? `${snapshot.lastCompletedCount}/${snapshot.lastBatchTotal} completed`
        : `${snapshot.lastCompletedCount} completed`;
    return { title: `${APP_TITLE} — ${label}`, counts };
  }

  return { title: APP_TITLE, counts };
}

/**
 * Unified OS window title resolver across EVERY subsystem via normalized `ActivityJob[]`.
 * Active downloading/converting jobs from Music & Video, Social, Universal, Direct,
 * M3U8, and Local Conversions are all counted consistently with zero ghost denominators.
 */
export function resolveUnifiedWindowTitle(
  activities: ActivityJob[],
  inForeground: boolean,
): { title: string; activeCount: number; failedCount: number; attentionCount: number } {
  const seen = new Set<string>();
  let activeCount = 0;
  let failedCount = 0;
  let attentionCount = 0;
  let activeTotal = 0;
  const activeSessions = new Set<string>();

  for (const a of activities) {
    if (seen.has(a.id)) continue;
    seen.add(a.id);
    if (
      a.status === 'downloading' ||
      a.status === 'converting' ||
      a.status === 'resolving' ||
      a.status === 'verifying' ||
      a.status === 'running'
    ) {
      activeCount++;
      activeTotal++;
      if (a.session_id) activeSessions.add(a.session_id);
    } else if (a.status === 'ready' || a.status === 'pending') {
      if (a.status === 'ready' && a.session_id) activeSessions.add(a.session_id);
    } else if (a.status === 'failed') {
      failedCount++;
      attentionCount++;
    } else if (a.status === 'awaiting_review' || a.status === 'awaiting_authorization') {
      attentionCount++;
    }
  }

  if (activeCount > 0) {
    if (activeSessions.size > 0) {
      seen.clear();
      let sessionMembers = 0;
      for (const a of activities) {
        if (seen.has(a.id)) continue;
        seen.add(a.id);
        if (a.session_id && activeSessions.has(a.session_id)) {
          if (
            [
              'downloading',
              'converting',
              'resolving',
              'verifying',
              'running',
              'ready',
              'completed',
              'skipped',
            ].includes(a.status)
          ) {
            sessionMembers++;
          }
        } else if (
          a.status === 'downloading' ||
          a.status === 'converting' ||
          a.status === 'resolving' ||
          a.status === 'verifying' ||
          a.status === 'running'
        ) {
          sessionMembers++;
        }
      }
      activeTotal = Math.max(activeCount, sessionMembers);
    }
    return {
      title: `${APP_TITLE} — ${activeCount}/${activeTotal} active`,
      activeCount,
      failedCount,
      attentionCount,
    };
  }

  return {
    title: inForeground ? APP_TITLE : APP_TITLE,
    activeCount: 0,
    failedCount,
    attentionCount,
  };
}
