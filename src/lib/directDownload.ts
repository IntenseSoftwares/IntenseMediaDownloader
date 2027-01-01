import type { DirectAudioQueueResult, DownloadMode } from './types';

export interface DirectDownloadOutcome {
  queuedCount: number;
  failedCount: number;
  lastSessionId: string | null;
  statusMsg: string;
  errorMsg: string;
  shouldNavigateDownloads: boolean;
}

/**
 * Split raw textarea content into non-empty lines while preserving every character
 * inside each URL (only surrounding whitespace is trimmed).
 */
export function splitDirectInputLines(rawText: string): string[] {
  return rawText
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter((line) => line.length > 0);
}

/**
 * Format user-visible status and per-item error/warning messages from a
 * `queue_direct_audio` response without silently discarding any submitted line.
 */
export function formatDirectQueueOutcome(result: DirectAudioQueueResult): DirectDownloadOutcome {
  const errors: string[] = [];
  const warnings: string[] = [];

  for (const item of result.items) {
    if (!item.ok && item.error) {
      const label = item.raw_input.length > 90 ? `${item.raw_input.slice(0, 87)}…` : item.raw_input;
      errors.push(`${label}: ${item.error}`);
    } else if (item.ok) {
      if (item.warning) warnings.push(item.warning);
      if (item.metadata_warning) warnings.push(item.metadata_warning);
    }
  }

  let statusMsg = '';
  if (result.queued_count > 0) {
    statusMsg =
      result.failed_count > 0
        ? `Queued ${result.queued_count} direct audio download(s); ${result.failed_count} failed.`
        : `Queued ${result.queued_count} direct audio download(s).`;
    if (warnings.length > 0) {
      statusMsg += ` ${warnings[0]}`;
    }
  }

  return {
    queuedCount: result.queued_count,
    failedCount: result.failed_count,
    lastSessionId: result.last_session_id,
    statusMsg,
    errorMsg: errors.join('\n'),
    shouldNavigateDownloads: result.queued_count > 0 && result.failed_count === 0,
  };
}

/**
 * Execute an explicit Audio-mode Direct Download submission.
 * Never calls `resolvePreview`, never calls `queueCollection`, never inspects
 * live classification state, and never uses stale preview data.
 */
export async function executeDirectAudioDownload(
  rawText: string,
  mode: DownloadMode,
  queueDirectAudio: (rawInputs: string[]) => Promise<DirectAudioQueueResult>,
): Promise<DirectDownloadOutcome> {
  if (mode !== 'audio') {
    return {
      queuedCount: 0,
      failedCount: 0,
      lastSessionId: null,
      statusMsg: '',
      errorMsg: 'Direct Download is only available in Audio mode.',
      shouldNavigateDownloads: false,
    };
  }
  const lines = splitDirectInputLines(rawText);
  if (lines.length === 0) {
    return {
      queuedCount: 0,
      failedCount: 0,
      lastSessionId: null,
      statusMsg: '',
      errorMsg: 'Paste one or more HTTP/HTTPS media URLs first.',
      shouldNavigateDownloads: false,
    };
  }
  const res = await queueDirectAudio(lines);
  return formatDirectQueueOutcome(res);
}
