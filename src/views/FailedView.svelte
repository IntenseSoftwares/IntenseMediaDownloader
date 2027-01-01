<script lang="ts">
  import ConfirmDialog from '../components/ConfirmDialog.svelte';
  import CustomSelect from '../components/CustomSelect.svelte';
  import Icon from '../components/Icon.svelte';
  import { api } from '../lib/api';
  import {
    categoryLabel,
    formatTimeShort,
    operationLabel,
    sourceLabel,
    statusLabel,
  } from '../lib/format';
  import type { ActivityJob } from '../lib/types';

  interface Props {
    items: ActivityJob[];
    onReviewActivity: (item: ActivityJob) => void;
    onRefresh: () => void;
    onStartTutorial?: () => void;
  }

  let { items, onReviewActivity, onRefresh, onStartTutorial }: Props = $props();

  let kindFilter = $state<'all' | 'failed' | 'review'>('all');
  let providerFilter = $state('all');
  let search = $state('');
  let selectedIds = $state<Set<string>>(new Set());
  let expandedId = $state<string | null>(null);
  let brokenThumbs = $state<Set<string>>(new Set());
  let busy = $state(false);
  let feedback = $state('');

  function markThumbBroken(id: string) {
    if (brokenThumbs.has(id)) return;
    const next = new Set(brokenThumbs);
    next.add(id);
    brokenThumbs = next;
  }
  let confirmAction = $state<{
    title: string;
    message: string;
    confirmLabel: string;
    run: () => Promise<void>;
  } | null>(null);

  let failureCount = $derived(items.filter((i) => i.status === 'failed').length);
  let reviewCount = $derived(
    items.filter((i) => i.status === 'awaiting_review' || i.status === 'awaiting_authorization').length,
  );
  let retryableCount = $derived(items.filter((i) => i.can_retry).length);

  let availableProviders = $derived.by(() => {
    const map = new Map<string, string>([
      ['spotify', 'Spotify'],
      ['youtube_music', 'YouTube Music'],
      ['youtube', 'YouTube'],
      ['instagram', 'Instagram'],
      ['threads', 'Threads'],
      ['facebook', 'Facebook'],
      ['universal', 'Universal'],
      ['direct', 'Direct'],
      ['m3u8', 'M3U8'],
      ['conversion', 'Conversion'],
    ]);
    for (const i of items) {
      if (
        i.provider &&
        i.provider !== 'local' &&
        i.provider !== 'hls' &&
        i.source !== 'universal' &&
        !map.has(i.provider)
      ) {
        map.set(i.provider, i.provider_label || i.provider);
      }
    }
    return Array.from(map.entries());
  });

  function matchesProvider(item: ActivityJob, filter: string): boolean {
    if (filter === 'all') return true;
    switch (filter) {
      case 'universal':
        return item.source === 'universal' || item.provider === 'universal';
      case 'direct':
        return item.source === 'direct' || item.provider === 'direct';
      case 'm3u8':
        return item.source === 'm3u8' || item.provider === 'hls' || item.provider === 'm3u8';
      case 'conversion':
        return item.source === 'conversion' || item.provider === 'local' || item.operation === 'convert';
      default:
        return item.provider === filter;
    }
  }

  let filtered = $derived.by(() => {
    const q = search.trim().toLowerCase();
    return items.filter((i) => {
      if (kindFilter === 'failed' && i.status !== 'failed') return false;
      if (kindFilter === 'review' && i.status !== 'awaiting_review' && i.status !== 'awaiting_authorization') {
        return false;
      }
      if (!matchesProvider(i, providerFilter)) return false;
      if (q) {
        const hay = `${i.title} ${i.subtitle} ${i.provider_label} ${i.error_message ?? ''} ${i.stage} ${i.source}`.toLowerCase();
        if (!hay.includes(q)) return false;
      }
      return true;
    });
  });

  let allSelected = $derived(filtered.length > 0 && filtered.every((i) => selectedIds.has(i.id)));
  let selectedRetryableIds = $derived(
    Array.from(selectedIds).filter((id) => items.find((i) => i.id === id)?.can_retry),
  );

  function toggleOne(id: string) {
    const next = new Set(selectedIds);
    if (next.has(id)) next.delete(id);
    else next.add(id);
    selectedIds = next;
  }

  function toggleAll(checked: boolean) {
    selectedIds = checked ? new Set(filtered.map((i) => i.id)) : new Set();
  }

  async function retryOne(item: ActivityJob) {
    busy = true;
    try {
      await api.activityRetry(item.id);
      feedback = `Retrying "${item.title}" via ${sourceLabel(item.source)}.`;
      onRefresh();
    } catch (e) {
      feedback = String(e);
    } finally {
      busy = false;
    }
  }

  async function retrySelected() {
    if (selectedRetryableIds.length === 0) return;
    busy = true;
    try {
      const n = await api.activityRetryBulk(selectedRetryableIds);
      selectedIds = new Set();
      feedback = `Retrying ${n} eligible selected item(s) via their original engines.`;
      onRefresh();
    } finally {
      busy = false;
    }
  }

  async function retryAllEligible() {
    busy = true;
    try {
      const n = await api.activityRetryAllFailed();
      selectedIds = new Set();
      feedback = `Retrying ${n} eligible failure(s) via their original engines.`;
      onRefresh();
    } finally {
      busy = false;
    }
  }

  function askRemoveSelected() {
    const ids = Array.from(selectedIds);
    if (ids.length === 0) return;
    confirmAction = {
      title: 'Remove Failed Records',
      message: `Remove ${ids.length} selected record(s)?`,
      confirmLabel: `Remove ${ids.length}`,
      run: async () => {
        const n = await api.activityRemoveBulk(ids);
        selectedIds = new Set();
        feedback = `Removed ${n} record(s).`;
        onRefresh();
      },
    };
  }

  function askClearAllFailures() {
    if (failureCount === 0 && reviewCount === 0) return;
    confirmAction = {
      title: 'Clear All Failure Records',
      message: `Clear ${failureCount} failure record(s) from every provider?`,
      confirmLabel: `Clear ${failureCount} failures`,
      run: async () => {
        const n = await api.activityClearByStatus(['failed']);
        selectedIds = new Set();
        feedback = `Cleared ${n} failure record(s). Items needing approval were kept separate.`;
        onRefresh();
      },
    };
  }
</script>

<div class="page-header" data-tour="failed-header">
  <div>
    <h1 class="page-title">Failed &amp; Pending Review</h1>
    <p class="page-subtitle">
      {failureCount} failure(s){#if reviewCount > 0} · {reviewCount} awaiting review/authorization{/if} across all providers
    </p>
  </div>
  <div class="row" data-tour="failed-actions">
    {#if onStartTutorial}
      <button class="btn btn-ghost btn-sm" onclick={onStartTutorial} title="Open Failed tutorial">
        <Icon name="help" size={14} /> Tutorial
      </button>
    {/if}
    {#if retryableCount > 0}
      <button class="btn btn-primary" disabled={busy} onclick={retryAllEligible}>
        <Icon name="refresh" size={14} /> Retry All Eligible ({retryableCount})
      </button>
    {/if}
    {#if failureCount > 0}
      <button class="btn btn-danger" disabled={busy} onclick={askClearAllFailures}>
        <Icon name="trash" size={14} /> Clear Failures
      </button>
    {/if}
    <button class="btn" onclick={onRefresh}><Icon name="refresh" size={14} /> Refresh</button>
  </div>
</div>

<div class="page-body">
  {#if feedback}
    <div class="notice notice-info" style="justify-content: space-between;">
      <span>{feedback}</span>
      <button type="button" class="btn btn-ghost btn-sm" aria-label="Dismiss message" onclick={() => (feedback = '')}><Icon name="x" size={12} /></button>
    </div>
  {/if}

  <div class="row-wrap" data-tour="failed-filters">
    <div class="segmented" role="tablist" aria-label="Attention type">
      <button role="tab" aria-selected={kindFilter === 'all'} class:active={kindFilter === 'all'} onclick={() => (kindFilter = 'all')}>
        All ({items.length})
      </button>
      <button role="tab" aria-selected={kindFilter === 'failed'} class:active={kindFilter === 'failed'} onclick={() => (kindFilter = 'failed')}>
        Failures ({failureCount})
      </button>
      <button role="tab" aria-selected={kindFilter === 'review'} class:active={kindFilter === 'review'} onclick={() => (kindFilter = 'review')}>
        Needs Review / Auth ({reviewCount})
      </button>
    </div>
    <input class="input" style="width: 220px;" aria-label="Search failed items" bind:value={search} placeholder="Search errors or items…" />
    <CustomSelect
      value={providerFilter}
      width="165px"
      ariaLabel="Filter by provider"
      options={[
        { value: 'all', label: 'All providers' },
        ...availableProviders.map(([key, label]) => ({ value: key, label })),
      ]}
      onChange={(v) => (providerFilter = v)}
    />
  </div>

  {#if selectedIds.size > 0}
    <div class="bulk-bar">
      <span style="font-weight: 500;">{selectedIds.size} selected</span>
      <div class="row">
        <button class="btn btn-sm" onclick={() => (selectedIds = new Set())}>Clear Selection</button>
        {#if selectedRetryableIds.length > 0}
          <button class="btn btn-primary btn-sm" disabled={busy} onclick={retrySelected}>
            Retry Selected ({selectedRetryableIds.length})
          </button>
        {/if}
        <button class="btn btn-danger btn-sm" disabled={busy} onclick={askRemoveSelected}>
          Remove Selected ({selectedIds.size})
        </button>
      </div>
    </div>
  {/if}

  <div data-tour="failed-list-section">
  {#if filtered.length === 0}
    <div class="empty-state">
      <h3>Everything is clear</h3>
      <p>No failed downloads, conversion errors, or items awaiting approval across any provider right now.</p>
    </div>
  {:else}
    <div class="table-wrap">
      <table class="data-table">
        <thead>
          <tr>
            <th style="width: 32px;">
              <input
                class="row-check"
                type="checkbox"
                checked={allSelected}
                onchange={(e) => toggleAll((e.currentTarget as HTMLInputElement).checked)}
                aria-label="Select all entries"
              />
            </th>
            <th>Item</th>
            <th>Source / Provider</th>
            <th>Stage</th>
            <th>Status</th>
            <th>Error / Reason</th>
            <th>Time</th>
            <th>Actions</th>
          </tr>
        </thead>
        <tbody>
          {#each filtered as item (item.id)}
            {@const needsApproval = item.status === 'awaiting_review' || item.status === 'awaiting_authorization'}
            <tr class:selected={selectedIds.has(item.id)}>
              <td>
                <input
                  class="row-check"
                  type="checkbox"
                  checked={selectedIds.has(item.id)}
                  onchange={() => toggleOne(item.id)}
                />
              </td>
              <td class="cell-truncate" style="max-width: 240px;">
                <div class="row" style="gap: 8px; min-width: 0;">
                  {#if item.thumbnail_url && !brokenThumbs.has(item.id)}
                    <img
                      class="activity-thumb"
                      src={item.thumbnail_url}
                      alt=""
                      loading="lazy"
                      onerror={() => markThumbBroken(item.id)}
                    />
                  {/if}
                  <div style="min-width: 0;">
                    <div style="font-weight: 500; overflow: hidden; text-overflow: ellipsis; white-space: nowrap;">{item.title}</div>
                    <div class="muted" style="font-size: 11px;">
                      {categoryLabel(item.media_category)} · {operationLabel(item.operation)}
                      {#if item.source_kind === 'direct_source_audio'}
                        · Direct
                      {/if}
                    </div>
                  </div>
                </div>
              </td>
              <td>
                <div class="row" style="gap: 4px;">
                  <span class="badge">{item.provider_label}</span>
                  <span class="muted" style="font-size: 11px;">{sourceLabel(item.source)}</span>
                </div>
              </td>
              <td class="muted" style="white-space: nowrap;">{statusLabel(item.stage)}</td>
              <td>
                <span class="badge {needsApproval ? 'badge-warn' : 'badge-err'}">
                  {statusLabel(item.status)}
                </span>
              </td>
              <td class="cell-truncate muted" style="max-width: 260px;" title={item.error_message || ''}>
                {item.error_message || (needsApproval ? 'Approval required before downloading' : '—')}
              </td>
              <td class="muted" style="white-space: nowrap;">{formatTimeShort(item.updated_at)}</td>
              <td>
                <div class="row" style="gap: 4px;">
                  <button
                    class="btn btn-ghost btn-sm"
                    title="Diagnostics"
                    onclick={() => (expandedId = expandedId === item.id ? null : item.id)}
                  >
                    <Icon name="info" size={13} />
                  </button>
                  {#if needsApproval}
                    <button class="btn btn-primary btn-sm" onclick={() => onReviewActivity(item)}>
                      Review
                    </button>
                  {:else}
                    {#if item.can_review}
                      <button class="btn btn-sm" onclick={() => onReviewActivity(item)}>Review</button>
                    {/if}
                    {#if item.can_retry}
                      <button class="btn btn-primary btn-sm" disabled={busy} onclick={() => retryOne(item)}>
                        Retry
                      </button>
                    {/if}
                  {/if}
                  <button
                    class="btn btn-ghost btn-sm"
                    title="Remove record"
                    onclick={async () => {
                      await api.activityRemove(item.id);
                      const next = new Set(selectedIds);
                      next.delete(item.id);
                      selectedIds = next;
                      onRefresh();
                    }}
                  >
                    <Icon name="trash" size={13} />
                  </button>
                </div>
              </td>
            </tr>
            {#if expandedId === item.id}
              <tr>
                <td colspan="8" style="background: var(--bg-subtle); padding: 12px 16px;">
                  <div class="field-label">Diagnostics</div>
                  <div class="diag-grid">
                    <div class="diag-item"><strong>Subsystem:</strong> {sourceLabel(item.source)}</div>
                    <div class="diag-item"><strong>Provider:</strong> {item.provider_label}</div>
                    <div class="diag-item"><strong>Stage:</strong> {item.stage}</div>
                    <div class="diag-item"><strong>Retries:</strong> {item.retries_used}</div>
                    <div class="diag-item"><strong>Operation:</strong> {operationLabel(item.operation)}</div>
                    <div class="diag-item"><strong>Formats:</strong> {item.input_format || '—'} → {item.output_format || '—'}</div>
                    <div class="diag-item"><strong>Error Kind:</strong> {item.error_kind || 'general'}</div>
                    <div class="diag-item"><strong>Retryable:</strong> {item.can_retry ? 'Yes' : 'Review required'}</div>
                  </div>
                  {#if item.warnings && item.warnings.length > 0}
                    <div class="notice notice-warn" style="margin-top: 8px;">
                      <div>
                        {#each item.warnings as w}
                          <div>{w}</div>
                        {/each}
                      </div>
                    </div>
                  {/if}
                  {#if item.error_message}
                    <div class="mono muted" style="margin-top: 8px; word-break: break-word;">Error: {item.error_message}</div>
                  {/if}
                  {#if item.original_url}
                    <div class="mono muted" style="margin-top: 4px; word-break: break-all;">URL: {item.original_url}</div>
                  {/if}
                  {#if item.destination_dir}
                    <div class="mono muted" style="margin-top: 4px; word-break: break-all;">Destination: {item.destination_dir}</div>
                  {/if}
                </td>
              </tr>
            {/if}
          {/each}
        </tbody>
      </table>
    </div>
  {/if}
  </div>
</div>

{#if confirmAction}
  <ConfirmDialog
    title={confirmAction.title}
    message={confirmAction.message}
    detail="Only database failure records are removed. Downloaded and converted files on disk are NOT deleted."
    confirmLabel={confirmAction.confirmLabel}
    danger={true}
    onCancel={() => (confirmAction = null)}
    onConfirm={async () => {
      const fn = confirmAction?.run;
      confirmAction = null;
      if (fn) await fn();
    }}
  />
{/if}
