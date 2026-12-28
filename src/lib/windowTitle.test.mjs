import assert from 'node:assert/strict';
import test from 'node:test';

// Standalone mirror check? Better: test the actual TS logic via Node 26 type-stripping
// or read/verify exact functions! Let's import format/windowTitle via dynamic ESM if supported,
// using a small inline helper shim that executes the exact `windowTitle.ts` source.
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const formatSrc = fs.readFileSync(path.join(__dirname, 'format.ts'), 'utf8');
const titleSrc = fs.readFileSync(path.join(__dirname, 'windowTitle.ts'), 'utf8');

// Check Node built-in stripTypeScriptTypes availability (Node 22.6+ / Node 26).
const moduleMod = await import('node:module');
const strip = moduleMod.stripTypeScriptTypes;

function loadTitleModule() {
  const fmtCode = strip(formatSrc.replace(/export /g, '')).replace(/import .*;\r?\n/g, '');
  const ttlCode = strip(
    titleSrc
      .replace(/import .*;\r?\n/g, '')
      .replace(/export /g, ''),
  );
  const ctx = vm.createContext({
    Set,
    Math,
    Number,
    Date,
    console,
  });
  vm.runInContext(
    `${fmtCode}\n${ttlCode}\nthis.__exports = { APP_TITLE, createEmptyBatchSnapshot, computeActivityCounts, resolveWindowTitle, jobOverallStatus };`,
    ctx,
  );
  return ctx.__exports;
}

const {
  APP_TITLE,
  createEmptyBatchSnapshot,
  computeActivityCounts,
  resolveWindowTitle,
  jobOverallStatus,
} = loadTitleModule();

function makeJob(id, sessionId, overrides = {}) {
  return {
    job_id: id,
    session_id: sessionId,
    is_complete: false,
    output_path: null,
    stages: {
      metadata: 'done',
      matching: 'pending',
      downloading: 'pending',
      conversion: 'pending',
      tagging: 'pending',
      artwork: 'pending',
      verification: 'pending',
      ...(overrides.stages || {}),
    },
    ...(overrides.rest || {}),
  };
}

function makeDirect(id, status) {
  return { id, status };
}

test('plain title when 5 pending and 0 active (never shows 0/8 downloading)', () => {
  const jobs = [1, 2, 3, 4, 5].map((i) => makeJob(`j${i}`, 's1'));
  const snap = createEmptyBatchSnapshot();
  const res = resolveWindowTitle(jobs, [], true, snap);
  assert.equal(res.title, APP_TITLE);
  assert.equal(res.counts.activeDownloading, 0);
  assert.equal(res.counts.trackPending, 5);
});

test('counts ready status separately from pending and awaiting approval', () => {
  const jobs = [
    makeJob('j1', 's1', { stages: { matching: 'done', downloading: 'ready' } }),
    makeJob('j2', 's1', { stages: { matching: 'needs_review' } }),
    makeJob('j3', 's1', { stages: { matching: 'needs_authorization' } }),
    makeJob('j4', 's1'),
  ];
  assert.equal(jobOverallStatus(jobs[0]), 'ready');
  assert.equal(jobOverallStatus(jobs[1]), 'needs_review');
  assert.equal(jobOverallStatus(jobs[2]), 'needs_authorization');
  assert.equal(jobOverallStatus(jobs[3]), 'pending');

  const counts = computeActivityCounts(jobs, []);
  assert.equal(counts.trackReady, 1);
  assert.equal(counts.trackAwaitingApproval, 2);
  assert.equal(counts.trackPending, 1);
  assert.equal(counts.activeDownloading, 0);
});

test('shows accurate downloading count without historical or awaiting-approval bloat', () => {
  const jobs = [
    // Historical completed session (MUST NOT pollute active denominator!)
    makeJob('old1', 'old_ses', {
      stages: { matching: 'done', downloading: 'done', verification: 'done' },
      rest: { is_complete: true },
    }),
    // Active session with 2 running, 3 ready, 1 failed, 1 awaiting review
    makeJob('a1', 's1', { stages: { matching: 'done', downloading: 'running' } }),
    makeJob('a2', 's1', { stages: { matching: 'done', downloading: 'running' } }),
    makeJob('a3', 's1', { stages: { matching: 'done', downloading: 'ready' } }),
    makeJob('a4', 's1', { stages: { matching: 'done', downloading: 'ready' } }),
    makeJob('a5', 's1', { stages: { matching: 'done', downloading: 'ready' } }),
    makeJob('a6', 's1', { stages: { matching: 'done', downloading: 'failed' } }),
    makeJob('a7', 's1', { stages: { matching: 'needs_review' } }),
    // Duplicate job_id MUST NOT double-count!
    makeJob('a1', 's1', { stages: { matching: 'done', downloading: 'running' } }),
  ];
  const snap = createEmptyBatchSnapshot();
  const res = resolveWindowTitle(jobs, [], true, snap);
  assert.equal(res.title, `${APP_TITLE} — 2/5 downloading`);
  assert.equal(res.counts.activeDownloading, 2);
  assert.equal(res.counts.batchTotal, 5);
});

test('aggregates concurrent sessions and direct downloads without double-counting', () => {
  const jobs = [
    makeJob('a1', 's1', { stages: { matching: 'done', downloading: 'running' } }),
    makeJob('b1', 's2', { stages: { matching: 'done', downloading: 'running' } }),
    makeJob('b2', 's2', { stages: { matching: 'done', downloading: 'ready' } }),
  ];
  const directs = [
    makeDirect('d1', 'downloading'),
    makeDirect('d1', 'downloading'), // duplicate
    makeDirect('d2', 'completed'),   // historical direct
  ];
  const snap = createEmptyBatchSnapshot();
  const res = resolveWindowTitle(jobs, directs, true, snap);
  assert.equal(res.title, `${APP_TITLE} — 3/4 downloading`);
});

test('shows completed count while backgrounded and restores plain title on focus', () => {
  const snap = createEmptyBatchSnapshot();
  const activeJobs = [
    makeJob('j1', 's1', { stages: { matching: 'done', downloading: 'running' } }),
    makeJob('j2', 's1', { stages: { matching: 'done', downloading: 'ready' } }),
    makeJob('j3', 's1', { stages: { matching: 'done', downloading: 'failed' } }),
  ];
  let r = resolveWindowTitle(activeJobs, [], false, snap);
  assert.equal(r.title, `${APP_TITLE} — 1/2 downloading`);

  const finishedJobs = [
    makeJob('j1', 's1', { stages: { matching: 'done', downloading: 'done', verification: 'done' }, rest: { is_complete: true } }),
    makeJob('j2', 's1', { stages: { matching: 'done', downloading: 'done', verification: 'done' }, rest: { is_complete: true } }),
    makeJob('j3', 's1', { stages: { matching: 'done', downloading: 'failed' } }),
  ];
  r = resolveWindowTitle(finishedJobs, [], false, snap);
  assert.equal(r.title, `${APP_TITLE} — 2/3 completed`);

  // User returns to foreground -> plain app title restored!
  r = resolveWindowTitle(finishedJobs, [], true, snap);
  assert.equal(r.title, APP_TITLE);
});

test('prunes deleted jobs so ghost denominators never linger', () => {
  const snap = createEmptyBatchSnapshot();
  let r = resolveWindowTitle(
    [
      makeJob('j1', 's1', { stages: { matching: 'done', downloading: 'running' } }),
      makeJob('j2', 's2', { stages: { matching: 'done', downloading: 'running' } }),
    ],
    [],
    true,
    snap,
  );
  assert.equal(r.title, `${APP_TITLE} — 2/2 downloading`);

  // Remove s2 completely and pause j1 -> plain title, NOT 0/2!
  r = resolveWindowTitle(
    [makeJob('j1', 's1', { stages: { matching: 'done', downloading: 'paused' } })],
    [],
    true,
    snap,
  );
  assert.equal(r.title, APP_TITLE);
});
