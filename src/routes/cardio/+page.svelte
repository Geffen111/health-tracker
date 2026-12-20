<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount } from 'svelte';
  import { page } from '$app/stores';
  import { formatDateLong, formatDateShort, todayISO, shiftISO } from '$lib/formatDate';
  import DayPicker from '$lib/components/DayPicker.svelte';
  import { dateFromUrl, pushDate, dateHref } from '$lib/dateParam';
  import Chart from '$lib/Chart.svelte';
  import { recallView, rememberView, oneOf } from '$lib/viewState';
  import { features } from '$lib/stores/features.svelte';
  import { dailyAverages, type BpSeries } from '$lib/bpCorrection';
  import { showToast } from '$lib/stores/toast.svelte';

  let today = $state(todayISO());
  let nowTime = new Date().toTimeString().slice(0, 5);
  let selectedDate = $state(dateFromUrl($page.url));
  let bpReadings = $state<any[]>([]);
  // The HR section always reports the day BEFORE the selected date. Today's synced
  // figures aren't complete until the day ends, and for consistency every selected
  // day shows its prior day (the "Yesterday" label makes this explicit).
  //
  // Read-only: resting HR is typed on the Daily Log, in the full-day totals band of
  // its previous-day column — the same date this card shows. Two autosaving editors
  // for one column is how you get edits that quietly revert.
  let hrLog = $state<any>(null);
  let hrDate = $derived(shiftISO(selectedDate, -1));
  let banner = $state(false);
  let calDays = $state<number | null>(null);
  let lastCal = $state<any>(null);
  let calHistory = $state<any[]>([]);
  let calDate = $state(today);
  let calTime = $state(nowTime);
  // Optional readings taken at the calibration (cuff it was calibrated against, and the
  // watch's reading just before). Recorded, they anchor the adjustment directly.
  let calCuffSys = $state('');
  let calCuffDia = $state('');
  let calWatchSys = $state('');
  let calWatchDia = $state('');

  let nTime = $state('');
  let nSys = $state('');
  let nDia = $state('');
  let nPulse = $state('');
  let nNote = $state('');
  // Kept between readings on purpose: when a cuff is being checked against the
  // watch it is the same device for every reading of the session.
  let nSource = $state('');

  // History chart: a couplet selector + range toggle. Each couplet's two series
  // sit on a left and right y-axis so differing scales read clearly.
  // Chart settings survive leaving the page (see $lib/viewState).
  const saved = recallView<any>('cardio');
  let histDays = $state<number>(typeof saved.histDays === 'number' ? saved.histDays : 30);
  let histMetric = $state<'bp' | 'minmax' | 'avg'>(oneOf(saved.histMetric, ['bp', 'minmax', 'avg'] as const, 'bp'));
  // BP chart: watch readings adjusted for calibration shifts (default) or as measured.
  let bpAdjusted = $state(saved.bpAdjusted !== false);
  $effect(() => rememberView('cardio', { histDays, histMetric, bpAdjusted }));
  let histLogs = $state<any[]>([]);   // daily_logs (HR fields), oldest first
  // Raw and calibration-adjusted readings from the backend (load_bp_series), which the
  // weekly summary uses too: each calibration shifts the watch's readings by the cuff's
  // error that day, and the steps are measured and taken out. Reloaded when a
  // calibration or reading is added or deleted.
  let bpSeries = $state<BpSeries>({ raw: [], adjusted: [], periods: [] });
  let bpHistory = $derived.by(() => {
    const from = shiftISO(today, -60);
    const adjusted = bpAdjusted && features.health_sync;
    return dailyAverages(adjusted ? bpSeries.adjusted : bpSeries.raw).filter((d) => d.log_date >= from);
  });
  // Periods whose readings were moved, newest first, for the note under the chart.
  let bpShifts = $derived(
    bpSeries.periods
      .filter((p) => p.days > 0 && (Math.abs(p.sys) >= 0.5 || Math.abs(p.dia) >= 0.5))
      .reverse(),
  );
  function signed(v: number): string {
    const r = Math.round(v);
    return r > 0 ? `+${r}` : r < 0 ? `−${-r}` : '0';
  }

  const HIST: Record<string, { label: string; src: 'bp' | 'hr'; unit: string; a: { key: string; label: string; color: string }; b: { key: string; label: string; color: string } }> = {
    bp: { label: 'Blood pressure', src: 'bp', unit: 'mmHg', a: { key: 'avg_systolic', label: 'Systolic', color: 'var(--red)' }, b: { key: 'avg_diastolic', label: 'Diastolic', color: 'var(--peri)' } },
    minmax: { label: 'Min / Max HR', src: 'hr', unit: 'bpm', a: { key: 'hr_min', label: 'Min HR', color: 'var(--peri)' }, b: { key: 'hr_max', label: 'Max HR', color: 'var(--red)' } },
    avg: { label: 'Avg / Resting HR', src: 'hr', unit: 'bpm', a: { key: 'ave_hr', label: 'Avg HR', color: 'var(--accent)' }, b: { key: 'ave_resting_hr', label: 'Resting HR', color: 'var(--amber)' } },
  };

  let histCfg = $derived(HIST[histMetric]);
  let histRows = $derived.by(() => {
    const src = histCfg.src === 'bp' ? bpHistory : histLogs;
    const sorted = [...src].sort((a, b) => a.log_date.localeCompare(b.log_date));
    return sorted.slice(-histDays);
  });
  let histLabels = $derived(histRows.map((r: any) => formatDateShort(r.log_date)));

  // BP and Min/Max HR are ranges, so each day reads best as a vertical connector with
  // a hollow marker at each end (low & high) rather than two horizontal trend lines.
  // Avg/Resting HR aren't a range, so they stay as two independent lines.
  let isRange = $derived(histMetric === 'bp' || histMetric === 'minmax');
  let rangeColor = $derived(histMetric === 'bp' ? 'var(--red)' : 'var(--accent)');

  function lowHigh(r: any): { low: number | null; high: number | null } {
    const v1 = r[histCfg.a.key], v2 = r[histCfg.b.key];
    if (v1 == null || v2 == null) return { low: null, high: null };
    return { low: Math.min(v1, v2), high: Math.max(v1, v2) };
  }

  let histDatasets = $derived.by(() => {
    if (isRange) {
      const color = rangeColor;
      const ring = {
        showLine: false,
        pointRadius: 4,
        pointHoverRadius: 6,
        pointBorderColor: color,
        pointBackgroundColor: 'var(--card)', // hollow centre, theme-aware
        pointBorderWidth: 2,
        borderColor: color,
        backgroundColor: color,
        order: 1,
      };
      return [
        // Vertical connector: a thin floating bar from the day's low to its high.
        {
          type: 'bar',
          label: '_range',
          data: histRows.map((r: any) => { const { low, high } = lowHigh(r); return low != null && high != null ? [low, high] : null; }),
          backgroundColor: color,
          borderWidth: 0,
          barThickness: 3,
          order: 2,
        },
        { type: 'line', label: histMetric === 'bp' ? 'Systolic' : 'Max HR', data: histRows.map((r: any) => lowHigh(r).high), ...ring },
        { type: 'line', label: histMetric === 'bp' ? 'Diastolic' : 'Min HR', data: histRows.map((r: any) => lowHigh(r).low), ...ring },
      ];
    }
    return [
      { label: histCfg.a.label, data: histRows.map((r: any) => r[histCfg.a.key] ?? null), borderColor: histCfg.a.color, backgroundColor: histCfg.a.color },
      { label: histCfg.b.label, data: histRows.map((r: any) => r[histCfg.b.key] ?? null), borderColor: histCfg.b.color, backgroundColor: histCfg.b.color },
    ];
  });
  // Focus the y-axis on the data range (with a little padding) so the chart isn't
  // dominated by empty space below the lowest reading; an outlier widens it naturally.
  let histYRange = $derived.by(() => {
    const vals: number[] = [];
    for (const r of histRows) {
      for (const key of [histCfg.a.key, histCfg.b.key]) {
        const v = r[key];
        if (v != null) vals.push(v);
      }
    }
    if (vals.length === 0) return { min: undefined, max: undefined };
    const lo = Math.min(...vals), hi = Math.max(...vals);
    const pad = Math.max(3, Math.round((hi - lo) * 0.12));
    return { min: Math.max(0, Math.floor(lo - pad)), max: Math.ceil(hi + pad) };
  });
  let histOptions = $derived({
    elements: { point: { radius: 2, hoverRadius: 5 } },
    spanGaps: true,
    interaction: { mode: 'index', intersect: false },
    scales: {
      y: { type: 'linear', min: histYRange.min, max: histYRange.max, grid: { color: 'var(--border)' }, ticks: { color: 'var(--ts)', font: { size: 11 } } },
      x: { grid: { display: false }, ticks: { color: 'var(--tm)', font: { size: 10 }, maxTicksLimit: 6 } },
    },
    plugins: {
      legend: { display: !isRange, labels: { color: 'var(--ts)', font: { size: 11 }, boxWidth: 10, padding: 12 } },
      // The connector bar is a visual aid, not a data series — keep it out of tooltips.
      tooltip: { filter: (item: any) => item.dataset.label !== '_range' },
    },
  });
  let histHasData = $derived(histDatasets.some((d: any) => (d.data as any[]).some((v: any) => v != null)));

  onMount(() => { loadAll(); });

  async function loadAll() {
    await Promise.all([loadBP(), loadDailyLog(), loadCal(), loadHistory()]);
  }

  async function loadHistory() {
    try {
      [histLogs, bpSeries] = await Promise.all([
        invoke<any[]>('list_daily_logs', { limit: 60, offset: 0 }),
        invoke<BpSeries>('get_bp_series'),
      ]);
    } catch (e) { console.error('Error loading cardio history:', e); }
  }

  async function loadBP() {
    try {
      bpReadings = await invoke('get_bp_for_date', { date: selectedDate });
    } catch (e) { console.error('Error loading BP:', e); }
  }

  async function loadDailyLog() {
    try {
      const logs: any[] = await invoke('list_daily_logs', { limit: 30, offset: 0 });
      hrLog = logs.find((l: any) => l.log_date === hrDate) || null;
    } catch (e) { console.error('Error loading daily logs:', e); }
  }

  async function loadCal() {
    try {
      calDays = await invoke('days_since_calibration');
      const all: any[] = await invoke('list_watch_calibrations', { limit: 50 });
      // Most recent drives the "last calibrated" line; the rest become history.
      lastCal = all.length > 0 ? all[0] : null;
      calHistory = all.slice(1);
    } catch {}
  }

  async function deleteCal(id: number) {
    try {
      await invoke('delete_watch_calibration', { id });
      await Promise.all([loadCal(), loadHistory()]);
    } catch (e) { console.error('Error deleting calibration:', e); }
  }

  function goDay(d: string) { selectedDate = d; pushDate(selectedDate); loadBP(); loadDailyLog(); }
  function prevDay() { goDay(shiftISO(selectedDate, -1)); }
  function nextDay() { goDay(shiftISO(selectedDate, 1)); }

  // A reading synced from the watch. The sync owns these rows and refreshes their
  // numbers; anything else was typed in here and the sync never touches it.
  const WATCH = 'watch';
  function isWatch(r: any) { return r.source === WATCH; }
  function sourceLabel(r: any) { return isWatch(r) ? 'Watch' : (r.source || 'Manual'); }

  async function addReading() {
    if (!nSys || !nDia) return;
    try {
      const nextNum = bpReadings.length > 0 ? Math.max(...bpReadings.map((r: any) => r.reading_num)) + 1 : 1;
      await invoke('upsert_bp', {
        bp: {
          log_date: selectedDate,
          reading_num: nextNum,
          time_taken: nTime || null,
          systolic: parseInt(nSys),
          diastolic: parseInt(nDia),
          pulse: nPulse ? parseInt(nPulse) : null,
          notes: nNote.trim() || null,
          // Typed in here, so never 'watch' — that tag is the sync's alone, and it
          // is what keeps a cuff reading and a watch reading minutes apart distinct.
          source: nSource.trim() || null,
        },
      });
      nTime = ''; nSys = ''; nDia = ''; nPulse = ''; nNote = '';
      await Promise.all([loadBP(), loadHistory()]);
    } catch (e) { console.error('Error saving BP:', e); }
  }

  /// Edit one free-text field on an existing reading. The whole row goes back so
  /// nothing else is nulled — including `source`, which keeps a synced row synced
  /// after its note is edited.
  async function saveField(r: any, field: 'notes' | 'source', value: string) {
    const next = value.trim() || null;
    if ((r[field] ?? null) === next) return;
    try {
      await invoke('upsert_bp', {
        bp: {
          log_date: r.log_date,
          reading_num: r.reading_num,
          time_taken: r.time_taken ?? null,
          systolic: r.systolic,
          diastolic: r.diastolic,
          pulse: r.pulse ?? null,
          notes: r.notes ?? null,
          source: r.source ?? null,
          [field]: next,
        },
      });
      await loadBP();
    } catch (e) { console.error('Error saving BP field:', e); }
  }

  async function deleteReading(readingNum: number) {
    try {
      await invoke('delete_bp', { logDate: selectedDate, readingNum });
      await Promise.all([loadBP(), loadHistory()]);
    } catch (e) { console.error('Error deleting BP:', e); }
  }

  let avgSys = $derived.by(() => {
    const valid = bpReadings.filter((r: any) => r.systolic != null && r.diastolic != null);
    return valid.length > 0 ? Math.round(valid.reduce((a: number, r: any) => a + r.systolic, 0) / valid.length) : null;
  });
  let avgDia = $derived.by(() => {
    const valid = bpReadings.filter((r: any) => r.systolic != null && r.diastolic != null);
    return valid.length > 0 ? Math.round(valid.reduce((a: number, r: any) => a + r.diastolic, 0) / valid.length) : null;
  });

  function tagFor(sys: number, dia: number): { tag: string; dot: string } {
    if (sys >= 140 || dia >= 90) return { tag: 'Elevated', dot: 'var(--amber)' };
    if (sys < 100 || dia < 65) return { tag: 'Low', dot: 'var(--peri)' };
    return { tag: 'Normal', dot: 'var(--accent)' };
  }

  let overdue = $derived(calDays != null && calDays >= 30);
  let calPct = $derived(calDays != null ? Math.min(100, Math.round((calDays / 30) * 100)) : 0);

  async function logCalibration() {
    const num = (v: string): number | null => {
      const n = parseInt(v, 10);
      return Number.isFinite(n) && n > 0 ? n : null;
    };
    const cuffS = num(calCuffSys), cuffD = num(calCuffDia);
    const watchS = num(calWatchSys), watchD = num(calWatchDia);
    if ((cuffS == null) !== (cuffD == null)) {
      showToast('Enter both cuff numbers, or leave both blank', 'error');
      return;
    }
    if ((watchS == null) !== (watchD == null)) {
      showToast('Enter both watch numbers, or leave both blank', 'error');
      return;
    }
    try {
      await invoke('log_watch_calibration', {
        calDate: calDate || null,
        calTime: calTime || null,
        cuffSystolic: cuffS,
        cuffDiastolic: cuffD,
        watchSystolic: watchS,
        watchDiastolic: watchD,
      });
      calCuffSys = ''; calCuffDia = ''; calWatchSys = ''; calWatchDia = '';
      await Promise.all([loadCal(), loadHistory()]);
      banner = true;
      setTimeout(() => banner = false, 3000);
    } catch (e) { console.error('Error logging calibration:', e); }
  }
</script>

<div class="page-header">
  <div>
    <div class="page-title">Cardio</div>
    <div class="page-subtitle">Blood pressure, heart rate &amp; monitor calibration</div>
  </div>
  <div class="header-actions">
    <div class="day-nav">
      <button class="day-arrow" onclick={prevDay} aria-label="Previous day">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M15 6l-6 6 6 6"/></svg>
      </button>
      <span class="day-label"><DayPicker date={selectedDate} label={formatDateLong(selectedDate)} onpick={goDay} /></span>
      <button class="day-arrow" onclick={nextDay} disabled={selectedDate === today} aria-label="Next day">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
      </button>
    </div>
  </div>
</div>

{#if banner}
  <div class="banner">
    <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="var(--accent)" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6L9 17l-5-5"/></svg>
    <span>Blood pressure monitor calibration logged.</span>
    <button class="banner-dismiss" onclick={() => banner = false}>Dismiss</button>
  </div>
{/if}

<div class="bp-hr-row">
  <div class="bp-card">
    <div class="bp-header">
      <div>
        <div class="card-heading">Blood pressure</div>
        <div class="card-subtitle">{bpReadings.length} reading{bpReadings.length !== 1 ? 's' : ''} today · daily average</div>
      </div>
      <div class="bp-avg">
        <span class="bp-avg-sys">{avgSys ?? '---'}</span>
        <span class="bp-avg-sep">/</span>
        <span class="bp-avg-dia">{avgDia ?? '---'}</span>
        <span class="bp-avg-unit">mmHg</span>
      </div>
    </div>
    <div class="bp-list">
      {#each bpReadings as r (r.reading_num)}
        {@const t = tagFor(r.systolic, r.diastolic)}
        <div class="bp-row">
          <div class="bp-main">
            <span class="bp-time">{r.time_taken ?? '--:--'}</span>
            <span class="bp-dot" style="background:{t.dot};"></span>
            <span class="bp-values">
              <strong>{r.systolic}/{r.diastolic}</strong> <span class="bp-unit">mmHg</span>
              {#if r.pulse}<span class="bp-pulse">{r.pulse}<span class="bp-unit"> bpm</span></span>{/if}
            </span>
            <span class="bp-tag">{t.tag}</span>
            {#if isWatch(r)}
              <span class="bp-src-badge" title="Synced from the watch">{sourceLabel(r)}</span>
            {:else}
              <input
                class="bp-edit src"
                value={r.source ?? ''}
                placeholder="Source"
                aria-label="Source device"
                title="Which monitor took this reading"
                onchange={(e) => saveField(r, 'source', e.currentTarget.value)}
              />
            {/if}
            <button class="bp-delete" onclick={() => deleteReading(r.reading_num)} aria-label="Delete reading">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
            </button>
          </div>
          <!-- Editable on every row, synced ones included: an imported comment is a
               starting point, not the last word. -->
          <input
            class="bp-edit note"
            value={r.notes ?? ''}
            placeholder="Note"
            aria-label="Note"
            onchange={(e) => saveField(r, 'notes', e.currentTarget.value)}
          />
        </div>
      {/each}
      <div class="bp-add">
        <input type="time" bind:value={nTime} class="bp-input time" aria-label="Reading time" />
        <input bind:value={nSys} placeholder="Sys" class="bp-input xs" />
        <span class="bp-slash">/</span>
        <input bind:value={nDia} placeholder="Dia" class="bp-input xs" />
        <input bind:value={nPulse} placeholder="Pulse" class="bp-input xs" aria-label="Pulse" />
        <input bind:value={nSource} placeholder="Source" class="bp-input src" aria-label="Source device" title="Which monitor took this reading - watch readings are tagged automatically by the sync" />
        <input bind:value={nNote} placeholder="Note" class="bp-input note" aria-label="Note" />
        <button class="add-reading-btn" onclick={addReading}>
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
          Add reading
        </button>
      </div>
    </div>
  </div>

  <div class="hr-card">
    <div class="hr-header">
      <span class="card-heading">Heart rate</span>
      {#if hrDate !== selectedDate}
        <span class="hr-day">Yesterday · {formatDateShort(hrDate)}</span>
      {/if}
    </div>
    <div class="hr-grid">
      <div class="hr-tile">
        <div class="hr-tile-label">Resting</div>
        <div class="hr-tile-val">{hrLog?.ave_resting_hr ?? '—'}<span class="hr-unit"> bpm</span></div>
      </div>
      <div class="hr-tile">
        <div class="hr-tile-label">Average</div>
        <div class="hr-tile-val">{hrLog?.ave_hr ?? '—'}<span class="hr-unit"> bpm</span></div>
      </div>
      <div class="hr-tile">
        <div class="hr-tile-label">Daily min</div>
        <div class="hr-tile-val">{hrLog?.hr_min ?? '—'}<span class="hr-unit"> bpm</span></div>
      </div>
      <div class="hr-tile">
        <div class="hr-tile-label">Daily max</div>
        <div class="hr-tile-val">{hrLog?.hr_max ?? '—'}<span class="hr-unit"> bpm</span></div>
      </div>
    </div>
    <div class="hr-note">
      Today's heart-rate figures aren't complete until the day ends, so this shows the most recent full day.
      Min &amp; max come from the watch's continuous monitoring; resting HR is typed on the
      <a class="hr-link" href={dateHref('/daily', selectedDate)}>Daily Log</a>.
    </div>
  </div>
</div>

<div class="hist-card">
  <div class="hist-header">
    <div>
      <div class="card-heading">History</div>
      <div class="card-subtitle">{histCfg.label} · {histDays} days{#if histMetric === 'bp' && features.health_sync} · {bpAdjusted ? 'watch readings adjusted for calibration' : 'as measured'}{/if}</div>
    </div>
    <div class="hist-controls">
      {#if histMetric === 'bp' && features.health_sync}
        <div class="seg" title="Adjusted lines the watch readings up with your cuff readings across calibrations">
          <button class="seg-btn" class:active={bpAdjusted} onclick={() => bpAdjusted = true}>Adjusted</button>
          <button class="seg-btn" class:active={!bpAdjusted} onclick={() => bpAdjusted = false}>As measured</button>
        </div>
      {/if}
      <div class="seg">
        <button class="seg-btn" class:active={histMetric === 'bp'} onclick={() => histMetric = 'bp'}>BP</button>
        <button class="seg-btn" class:active={histMetric === 'minmax'} onclick={() => histMetric = 'minmax'}>Min/Max HR</button>
        <button class="seg-btn" class:active={histMetric === 'avg'} onclick={() => histMetric = 'avg'}>Avg/Resting</button>
      </div>
      <div class="seg">
        <button class="seg-btn" class:active={histDays === 14} onclick={() => histDays = 14}>14D</button>
        <button class="seg-btn" class:active={histDays === 30} onclick={() => histDays = 30}>30D</button>
        <button class="seg-btn" class:active={histDays === 60} onclick={() => histDays = 60}>60D</button>
      </div>
    </div>
  </div>
  <div style="height:240px;">
    {#if histHasData}
      <Chart type={isRange ? 'bar' : 'line'} labels={histLabels} datasets={histDatasets} options={histOptions} chartArea="240px" />
    {:else}
      <div class="hist-empty">No {histCfg.label.toLowerCase()} data in this range.</div>
    {/if}
  </div>
  {#if histMetric === 'bp' && bpAdjusted && features.health_sync}
    <div class="hist-note">
      Watch readings are aligned to one smooth trend with your cuff readings as the reference: each
      calibration period's watch level is shifted to match it. A cuff reading counts for more than a
      watch day, the cuff and watch readings recorded at a calibration anchor that step directly, and
      watch rows that duplicate a cuff reading are left out. Cuff readings are shown as taken.
      {#if bpShifts.length}
        <span class="hist-shifts">
          {#each bpShifts as p}
            <span class="hist-shift">{p.from ? `From ${formatDateShort(p.from)}` : 'Before first calibration'}: {signed(p.sys)}/{signed(p.dia)}</span>
          {/each}
        </span>
      {/if}
    </div>
  {/if}
</div>

{#if features.health_sync}
<div class="cal-card">
  <div class="cal-icon">
    <svg width="22" height="22" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="8"/><path d="M12 8v4l2.5 2.5"/></svg>
  </div>
  <div class="cal-info">
    <div class="card-heading">Blood pressure monitor calibration</div>
    <div class="cal-status">
      {#if lastCal}
        Last calibrated: {formatDateLong(lastCal.cal_date)}{lastCal.cal_time ? ` · ${lastCal.cal_time}` : ''}
        {#if calDays != null}<span class="cal-due"> — {overdue ? 'recalibration overdue' : `next due in ${30 - calDays} days`}</span>{/if}
      {:else}
        No calibration logged yet — recommended every 30 days
      {/if}
    </div>
    <div class="cal-bar-track">
      <div class="cal-bar-fill" style="width:{calPct}%;background:{overdue ? 'var(--amber)' : 'var(--accent)'};"></div>
    </div>
    <div class="cal-hint">
      When you recalibrate: take a watch BP reading first, then the cuff reading you enter into the
      watch app (average them if it asks for several). Record the cuff value under <strong>Cuff</strong> and
      that <em>pre-calibration</em> watch reading under <strong>Watch</strong> — leave Watch blank if you
      didn't take one.
    </div>
  </div>
  <div class="cal-right">
    <div class="cal-entry">
      <input type="date" bind:value={calDate} max={today} class="cal-input" aria-label="Calibration date" />
      <input type="time" bind:value={calTime} class="cal-input" aria-label="Calibration time" />
      <button class="cal-btn" onclick={logCalibration}>
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>
        Log
      </button>
    </div>
    <div class="cal-entry" title="Optional: the cuff reading you calibrated against and the watch's reading just before. Recording these anchors the chart's calibration adjustment directly instead of estimating the step from your readings.">
      <span class="cal-label">Cuff</span>
      <input bind:value={calCuffSys} class="cal-input xs" placeholder="Sys" inputmode="numeric" aria-label="Cuff systolic" />
      <span class="cal-slash">/</span>
      <input bind:value={calCuffDia} class="cal-input xs" placeholder="Dia" inputmode="numeric" aria-label="Cuff diastolic" />
      <span class="cal-label">Watch</span>
      <input bind:value={calWatchSys} class="cal-input xs" placeholder="Sys" inputmode="numeric" aria-label="Watch systolic before calibration" />
      <span class="cal-slash">/</span>
      <input bind:value={calWatchDia} class="cal-input xs" placeholder="Dia" inputmode="numeric" aria-label="Watch diastolic before calibration" />
    </div>
  </div>
</div>

{#if calHistory.length > 0}
  <div class="cal-history-card">
    <div class="cal-history-heading">Calibration history</div>
    <div class="cal-history-list">
      {#each calHistory as c}
        <div class="cal-history-row">
          <span class="cal-history-date">{formatDateLong(c.cal_date)}</span>
          {#if (c.cuff_systolic && c.cuff_diastolic) || (c.watch_systolic && c.watch_diastolic)}
            <span class="cal-history-vals">
              {#if c.cuff_systolic && c.cuff_diastolic}cuff {c.cuff_systolic}/{c.cuff_diastolic}{/if}{#if c.cuff_systolic && c.cuff_diastolic && c.watch_systolic && c.watch_diastolic} · {/if}{#if c.watch_systolic && c.watch_diastolic}watch {c.watch_systolic}/{c.watch_diastolic}{/if}
            </span>
          {/if}
          <span class="cal-history-time">{c.cal_time ?? '--:--'}</span>
          <button class="cal-history-del" onclick={() => deleteCal(c.id)} aria-label="Delete calibration entry">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
          </button>
        </div>
      {/each}
    </div>
  </div>
{/if}
{/if}

<style>
  .page-header { display:flex; justify-content:space-between; align-items:flex-start; margin-bottom:22px; gap:16px; flex-wrap:wrap; }
  .page-title { font-family:'Source Serif 4',serif; font-size:30px; font-weight:600; color:var(--tp); letter-spacing:-.01em; }
  .page-subtitle { font-size:13.5px; color:var(--ts); margin-top:3px; }
  .header-actions { display:flex; align-items:center; gap:10px; }
  .day-nav { display:flex; align-items:center; gap:2px; background:var(--card); border:1px solid var(--border); border-radius:999px; padding:4px; box-shadow:var(--shadow); }
  .day-arrow { width:30px;height:30px;border-radius:50%;border:none;background:transparent;color:var(--ts);display:flex;align-items:center;justify-content:center;cursor:pointer; }
  .day-arrow:disabled { color:var(--tm); cursor:not-allowed; }
  .day-label { font-weight:700; font-size:13px; padding:0 6px; min-width:108px; text-align:center; }

  .banner { display:flex;align-items:center;gap:11px;background:var(--accent-soft);border:1px solid var(--border);border-radius:14px;padding:12px 16px;margin-bottom:16px; }
  .banner span { font-size:13px;color:var(--accent-fg);font-weight:600;flex:1; }
  .banner-dismiss { border:none;background:transparent;color:var(--ts);cursor:pointer;font-size:13px;font-weight:700; }

  .bp-hr-row { display:grid; grid-template-columns:1.5fr 1fr; gap:16px; margin-bottom:16px; }

  .bp-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:22px; box-shadow:var(--shadow); display:flex; flex-direction:column; gap:18px; }
  .bp-header { display:flex; justify-content:space-between; align-items:flex-end; }
  .card-heading { font-family:'Source Serif 4',serif; font-size:17px; font-weight:600; color:var(--tp); }
  .card-subtitle { font-size:12px; color:var(--ts); margin-top:2px; }
  .bp-avg { text-align:right; }
  .bp-avg-sys, .bp-avg-dia { font-family:'Source Serif 4',serif; font-size:34px; font-weight:600; color:var(--tp); letter-spacing:-.01em; font-variant-numeric:tabular-nums; }
  .bp-avg-sep { color:var(--ts); font-size:24px; }
  .bp-avg-unit { font-size:13px; color:var(--tm); }

  .bp-list { display:flex; flex-direction:column; border:1px solid var(--border); border-radius:14px; overflow:hidden; }
  .bp-row { display:flex; flex-direction:column; gap:2px; padding:10px 16px; border-bottom:1px solid var(--border); }
  .bp-main { display:flex; align-items:center; gap:14px; }
  .bp-time { font-size:12.5px; color:var(--ts); font-variant-numeric:tabular-nums; width:48px; font-weight:600; }
  .bp-dot { width:8px;height:8px;border-radius:50%;flex-shrink:0; }
  .bp-values { flex:1; font-size:14px; color:var(--tp); font-variant-numeric:tabular-nums; }
  .bp-values strong { font-weight:600; }
  .bp-pulse { margin-left:9px; color:var(--ts); font-size:12.5px; }
  .bp-unit { color:var(--tm); font-size:12px; font-weight:400; }
  .bp-tag { font-size:11.5px; color:var(--tm); }
  .bp-src-badge { font-size:10.5px; font-weight:700; color:var(--ts); background:var(--inset); border:1px solid var(--border); border-radius:999px; padding:2px 9px; white-space:nowrap; }
  .bp-delete { width:26px;height:26px;border-radius:50%;border:none;background:transparent;color:var(--tm);display:flex;align-items:center;justify-content:center;cursor:pointer; }

  /* Reads as plain text until hovered or focused, so a list of readings with no
     notes stays quiet while every one of them is still directly editable. */
  .bp-edit { background:transparent; border:1px solid transparent; border-radius:7px; padding:2px 6px; font-size:11.5px; color:var(--ts); font-family:inherit; }
  .bp-edit::placeholder { color:var(--tm); opacity:.55; }
  .bp-edit:hover { border-color:var(--border); }
  .bp-edit:focus { outline:none; border-color:var(--accent); background:var(--card); color:var(--tp); }
  .bp-edit.src { width:84px; text-align:center; flex-shrink:0; }
  .bp-edit.note { margin-left:62px; }

  .bp-add { display:flex; flex-wrap:wrap; align-items:center; gap:8px; padding:12px 14px; background:var(--inset); }
  .bp-input { background:var(--card); border:1px solid var(--border); border-radius:9px; padding:8px; font-size:12.5px; color:var(--tp); text-align:center; font-variant-numeric:tabular-nums; }
  .bp-input.time { width:auto; }
  .bp-input.xs { width:56px; }
  .bp-input.src { width:88px; text-align:left; font-variant-numeric:normal; }
  .bp-input.note { flex:1; min-width:96px; text-align:left; font-variant-numeric:normal; }
  .bp-slash { color:var(--tm); }
  .add-reading-btn { margin-left:auto; display:inline-flex; align-items:center; gap:6px; background:var(--accent); color:#fff; border:none; border-radius:999px; padding:8px 15px; font-size:12.5px; font-weight:700; cursor:pointer; white-space:nowrap; }

  .hr-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:22px; box-shadow:var(--shadow); display:flex; flex-direction:column; gap:16px; }
  .hr-header { display:flex; justify-content:space-between; align-items:center; }
  .hr-day { font-size:11.5px; color:var(--tm); font-weight:600; }
  .hr-grid { display:grid; grid-template-columns:1fr 1fr; gap:12px; }
  .hr-tile { background:var(--inset); border-radius:13px; padding:13px 14px; }
  .hr-tile-label { font-size:10px; letter-spacing:.05em; text-transform:uppercase; font-weight:800; color:var(--ts); }
  .hr-tile-val { font-family:'Source Serif 4',serif; font-size:25px; font-weight:600; color:var(--tp); }
  .hr-unit { font-size:12px; color:var(--tm); }
  .hr-note { font-size:11.5px; color:var(--ts); line-height:1.5; }
  .hr-link { color:var(--accent-fg); font-weight:700; text-decoration:none; }

  .cal-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:22px; box-shadow:var(--shadow); display:flex; align-items:center; gap:24px; flex-wrap:wrap; }
  .cal-icon { width:46px;height:46px;border-radius:13px;background:var(--accent-soft);display:flex;align-items:center;justify-content:center;flex-shrink:0;color:var(--accent); }
  .cal-info { flex:1; min-width:200px; }
  .cal-status { font-size:12.5px; color:var(--ts); margin-top:2px; }
  .cal-bar-track { height:7px; border-radius:999px; background:var(--inset); overflow:hidden; margin-top:11px; max-width:320px; }
  .cal-bar-fill { height:100%; border-radius:999px; }
  .cal-right { display:flex; flex-direction:column; align-items:flex-end; gap:10px; }
  .cal-due { color:var(--tm); }
  .cal-hint { font-size:11.5px; color:var(--tm); line-height:1.5; margin-top:9px; max-width:62ch; }
  .cal-hint strong { color:var(--ts); font-weight:700; }

  .hist-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:20px 22px; box-shadow:var(--shadow); margin-bottom:16px; display:flex; flex-direction:column; gap:16px; }
  .hist-header { display:flex; justify-content:space-between; align-items:flex-start; gap:14px; flex-wrap:wrap; }
  .hist-controls { display:flex; gap:8px; flex-wrap:wrap; }
  .seg { display:flex; background:var(--inset); border:1px solid var(--border); border-radius:999px; padding:3px; gap:2px; }
  .seg-btn { background:transparent; border:none; color:var(--ts); border-radius:999px; padding:6px 12px; font-size:12px; font-weight:700; cursor:pointer; font-family:inherit; white-space:nowrap; }
  .seg-btn.active { background:var(--accent); color:#fff; }
  .hist-note { font-size:11.5px; color:var(--tm); line-height:1.55; max-width:100ch; }
  .hist-shifts { display:flex; flex-wrap:wrap; gap:6px; margin-top:7px; }
  .hist-shift { font-size:11px; font-weight:700; color:var(--ts); background:var(--inset); border:1px solid var(--border); border-radius:999px; padding:2px 9px; font-variant-numeric:tabular-nums; }
  .hist-empty { height:100%; display:flex; align-items:center; justify-content:center; color:var(--tm); font-size:13px; }
  .cal-entry { display:flex; align-items:center; gap:8px; flex-wrap:wrap; justify-content:flex-end; }
  .cal-label { font-size:11px; font-weight:600; color:var(--tm); }
  .cal-slash { color:var(--tm); }
  .cal-input { background:var(--inset); border:1px solid var(--border); border-radius:9px; padding:8px 10px; font-size:12.5px; color:var(--tp); font-variant-numeric:tabular-nums; }
  .cal-input.xs { width:54px; text-align:center; padding:8px 6px; }
  .cal-btn { display:inline-flex; align-items:center; gap:7px; background:var(--accent); color:#fff; border:none; border-radius:999px; padding:10px 18px; font-size:13px; font-weight:700; cursor:pointer; }

  .cal-history-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:18px 22px; box-shadow:var(--shadow); margin-top:16px; }
  .cal-history-heading { font-size:10.5px; letter-spacing:.06em; text-transform:uppercase; font-weight:800; color:var(--ts); margin-bottom:10px; }
  .cal-history-list { display:flex; flex-direction:column; }
  .cal-history-row { display:flex; align-items:center; gap:14px; padding:9px 0; border-bottom:1px solid var(--border); }
  .cal-history-row:last-child { border-bottom:none; }
  .cal-history-date { font-size:13px; color:var(--tp); font-weight:600; flex:1; }
  .cal-history-time { font-size:12.5px; color:var(--ts); font-variant-numeric:tabular-nums; }
  .cal-history-vals { font-size:11.5px; color:var(--ts); font-variant-numeric:tabular-nums; white-space:nowrap; }
  .cal-history-del { width:26px; height:26px; border-radius:50%; border:none; background:transparent; color:var(--tm); display:flex; align-items:center; justify-content:center; cursor:pointer; }
  .cal-history-del:hover { color:var(--red); }
</style>