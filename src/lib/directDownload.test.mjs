import test from 'node:test';
import assert from 'node:assert/strict';
import {
  executeDirectAudioDownload,
  formatDirectQueueOutcome,
  splitDirectInputLines,
} from './directDownload.ts';

test('splitDirectInputLines preserves full URLs and trims surrounding whitespace only', () => {
  const raw = '  https://www.youtube.com/watch?v=AbCdEf12345&t=30&si=KeepMe \r\n\n  https://youtu.be/XyZ98765432?si=Foo  \n';
  assert.deepEqual(splitDirectInputLines(raw), [
    'https://www.youtube.com/watch?v=AbCdEf12345&t=30&si=KeepMe',
    'https://youtu.be/XyZ98765432?si=Foo',
  ]);
});

test('executeDirectAudioDownload calls queueDirectAudio directly with exact URLs', async () => {
  const calls = [];
  const exactUrl = 'https://www.youtube.com/watch?v=Mashup19Min&t=42&si=TokenABC';
  const outcome = await executeDirectAudioDownload(`  ${exactUrl}  `, 'audio', async (lines) => {
    calls.push(lines);
    return {
      queued_count: 1,
      failed_count: 0,
      last_session_id: 'ses_direct_1',
      items: [
        {
          raw_input: exactUrl,
          ok: true,
          session_id: 'ses_direct_1',
          job_id: 'job_direct_1',
          provider: 'youtube',
          error: null,
          warning: null,
        },
      ],
    };
  });

  assert.deepEqual(calls, [[exactUrl]]);
  assert.equal(outcome.queuedCount, 1);
  assert.equal(outcome.failedCount, 0);
  assert.equal(outcome.lastSessionId, 'ses_direct_1');
  assert.equal(outcome.shouldNavigateDownloads, true);
  assert.equal(outcome.errorMsg, '');
  assert.match(outcome.statusMsg, /Queued 1 direct audio download/);
});

test('executeDirectAudioDownload refuses video mode and empty input without API calls', async () => {
  let called = false;
  const videoOutcome = await executeDirectAudioDownload(
    'https://www.youtube.com/watch?v=AbCdEf12345',
    'video',
    async () => {
      called = true;
      throw new Error('should not call');
    },
  );
  assert.equal(called, false);
  assert.equal(videoOutcome.queuedCount, 0);
  assert.match(videoOutcome.errorMsg, /Audio mode/);

  const emptyOutcome = await executeDirectAudioDownload('   \n  \r\n ', 'audio', async () => {
    called = true;
    throw new Error('should not call');
  });
  assert.equal(called, false);
  assert.equal(emptyOutcome.queuedCount, 0);
  assert.match(emptyOutcome.errorMsg, /Paste one or more/);
});

test('formatDirectQueueOutcome preserves per-item errors including Spotify message', () => {
  const spotifyErr =
    'Direct extraction is not available for Spotify links. Spotify URLs are not raw downloadable media streams — use Add to Queue for normal Spotify matching.';
  const outcome = formatDirectQueueOutcome({
    queued_count: 1,
    failed_count: 2,
    last_session_id: 'ses_1',
    items: [
      {
        raw_input: 'https://www.youtube.com/watch?v=AbCdEf12345&list=PL1',
        ok: true,
        session_id: 'ses_1',
        job_id: 'job_1',
        provider: 'youtube',
        error: null,
        warning: 'Direct Download uses --no-playlist and extracts only this single video.',
      },
      {
        raw_input: 'https://open.spotify.com/track/4cOdK2wGLETKBW3PvgPWqT',
        ok: false,
        session_id: null,
        job_id: null,
        provider: null,
        error: spotifyErr,
        warning: null,
      },
      {
        raw_input: 'just search text',
        ok: false,
        session_id: null,
        job_id: null,
        provider: null,
        error: 'Enter a valid HTTP/HTTPS media URL.',
        warning: null,
      },
    ],
  });

  assert.equal(outcome.queuedCount, 1);
  assert.equal(outcome.failedCount, 2);
  assert.equal(outcome.shouldNavigateDownloads, false);
  assert.match(outcome.statusMsg, /Queued 1 direct audio download\(s\); 2 failed\./);
  assert.match(outcome.statusMsg, /--no-playlist/);
  assert.ok(outcome.errorMsg.includes(spotifyErr));
  assert.ok(outcome.errorMsg.includes('just search text'));
});

test('formatDirectQueueOutcome surfaces metadata title, thumbnail, and non-fatal metadata warning', () => {
  const outcome = formatDirectQueueOutcome({
    queued_count: 1,
    failed_count: 0,
    last_session_id: 'ses_meta_1',
    items: [
      {
        raw_input: 'https://www.youtube.com/watch?v=NoMeta12345',
        ok: true,
        session_id: 'ses_meta_1',
        job_id: 'job_meta_1',
        provider: 'youtube',
        title: 'YouTube Audio (NoMeta12345)',
        thumbnail_url: null,
        metadata_warning: 'Source metadata inspection timed out; using fallback filename and continuing direct download.',
        error: null,
        warning: null,
      },
    ],
  });

  assert.equal(outcome.queuedCount, 1);
  assert.equal(outcome.failedCount, 0);
  assert.equal(outcome.shouldNavigateDownloads, true);
  assert.match(outcome.statusMsg, /metadata inspection timed out/i);
  assert.equal(outcome.errorMsg, '');
});
