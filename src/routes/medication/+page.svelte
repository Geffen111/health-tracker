<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount, onDestroy } from 'svelte';
  import { page } from '$app/stores';
  import { formatDate, todayISO, shiftISO, formatDateLong, weekdayIndex } from '$lib/formatDate';
  import DayPicker from '$lib/components/DayPicker.svelte';
  import { dateFromUrl, pushDate } from '$lib/dateParam';
  import { showToast } from '$lib/stores/toast.svelte';
  import { confirmAction } from '$lib/stores/confirm.svelte';
  import { menuPosFor, menuStyle, type MenuPos } from '$lib/menuPosition';
  import MedSupply from '$lib/components/MedSupply.svelte';
  import {
    supplyName, supplyLevel, supplyAlerts, strengthSupplies,
    defaultTabletSplit, tabletsTotalAmount, serializeTabletCounts,
    formatTabletBreakdown, fractionalSingleHint, type Supply,
  } from '$lib/medSupply';
  import {
    repeatLabel, addRepeat, repeatBase, dueBadgeText,
    stepBadgeText, stepTimingText, type MedicationDue, type MedicationStep,
  } from '$lib/medSchedule';

  let medications = $state<any[]>([]);
  let schedule = $state<any[]>([]);            // all schedule items, flat
  let history = $state<any[]>([]);
  let todayDoses = $state<any[]>([]);
  let allDoses = $state<any[]>([]);   // every logged dose, for the history tree
  let medDue = $state<MedicationDue[]>([]);    // next due dates for non-daily repeats
  let steps = $state<MedicationStep[]>([]);    // pending planned dose changes
  let loading = $state(true);


  let today = $state(todayISO());
  let selectedDate = $state(dateFromUrl($page.url));

  function goDay(d: string) { selectedDate = d; pushDate(selectedDate); loadAll(); loadNote(); }
  function prevDay() { goDay(shiftISO(selectedDate, -1)); }
  function nextDay() { goDay(shiftISO(selectedDate, 1)); }
  function goToday() { selectedDate = today; pushDate(selectedDate); loadAll(); loadNote(); }

  // ── Day note ──
  // Collapsed unless the day already has a note. Saved as you type (debounced), on blur,
  // and before the day changes or the page closes. `noteDate` pins which day the text
  // belongs to, so a save that lands after the arrows moved on can't file it elsewhere.
  let noteText = $state('');
  let noteOpen = $state(false);
  let noteDate = '';   // set by loadNote before anything can be typed
  let noteSaved = '';
  let noteTimer: ReturnType<typeof setTimeout> | undefined;

  async function loadNote() {
    await saveNote();
    const date = selectedDate;
    try {
      const n = await invoke<string | null>('get_medication_note', { date });
      if (date !== selectedDate) return;
      noteDate = date;
      noteText = n ?? '';
      noteSaved = noteText;
      noteOpen = noteText.trim() !== '';
    } catch (e) {
      console.error('Error loading note:', e);
    }
  }

  function queueNoteSave() {
    clearTimeout(noteTimer);
    noteTimer = setTimeout(saveNote, 800);
  }

  async function saveNote() {
    clearTimeout(noteTimer);
    if (noteText === noteSaved) return;
    const text = noteText;
    try {
      await invoke('save_medication_note', { date: noteDate, note: text });
      noteSaved = text;
    } catch (e) {
      showToast(`Couldn't save the note: ${e}`, 'error');
    }
  }
  onDestroy(() => { void saveNote(); });

  // Inline "log a dose" form, keyed by medication id.
  let openId = $state<number | null>(null);
  let dosing = $state<Record<number, { amount: string; time: string; tabletCounts: Record<number, number> | null }>>({});

  // Add / edit medication forms.
  let showAddMed = $state(false);
  let nm = $state({ name: '', dose: '', unit: 'mg', time: '', type: 'regular', repeatEvery: '', repeatUnit: 'week', repeatAnchor: today });
  let editId = $state<number | null>(null);
  let edit = $state({ name: '', dose: '', unit: 'mg', time: '', type: 'regular', repeatEvery: '', repeatUnit: 'week', repeatAnchor: '' });

  // Inline history edit.
  let histEditId = $state<number | null>(null);
  let histEdit = $state({ event_date: '', detail: '', hide: false });

  // Schedule slot editing.
  let manageScheduleId = $state<number | null>(null);
  let newSlot = $state({ label: '', dose_amount: '', time_of_day: '', bulk_routine: null as string | null });

  // Supply & scripts panel (days-left counter, script fills), keyed by medication id.
  let supplyId = $state<number | null>(null);
  let supplies = $state<Supply[]>([]);
  async function loadSupplies() {
    try { supplies = await invoke<Supply[]>('list_medication_supplies'); } catch (e) { console.error('Error loading supplies:', e); }
  }
  function suppliesFor(medId: number): Supply[] {
    return supplies.filter((s) => s.medication_id === medId);
  }
  function getMed(medId: number): any | undefined {
    return medications.find((m) => m.id === medId);
  }
  function medStrengths(medId: number): Supply[] {
    return strengthSupplies(supplies, getMed(medId));
  }
  function stepTablet(
    counts: Record<number, number>,
    supplyId: number,
    delta: number,
    strengths: Supply[],
    onTotal: (amt: string) => void,
  ) {
    const cur = Number(counts[supplyId] ?? 0);
    const next = Math.max(0, Math.round((cur + delta) * 100) / 100);
    counts[supplyId] = next;
    onTotal(String(tabletsTotalAmount(counts, strengths)));
  }
  function setTabletInput(
    counts: Record<number, number>,
    supplyId: number,
    raw: string,
    strengths: Supply[],
    onTotal: (amt: string) => void,
  ) {
    const n = parseFloat(raw);
    counts[supplyId] = Number.isFinite(n) && n > 0 ? n : 0;
    onTotal(String(tabletsTotalAmount(counts, strengths)));
  }
  function openSupplyFor(medId: number) {
    useBulkId = null;
    openId = null;
    planId = null;
    supplyId = medId;
  }
  // The row's badges: one per supply ("8 mg · 23 days"), then any script reminders.
  function supplyBadges(med: any): { text: string; level: string; title: string }[] {
    const mine = suppliesFor(med.id);
    const out = mine.map((s) => {
      const nm = mine.length > 1 ? supplyName(s, med) : '';
      const pre = nm ? `${nm} · ` : '';
      if (s.needs_strength) return { text: `${pre}set strength`, level: 'low', title: 'Set the tablet strength so doses can be counted' };
      const count = s.days_left != null
        ? (s.days_left <= 0 ? 'run out' : `${s.days_left} day${s.days_left === 1 ? '' : 's'} left`)
        : `${Math.round(s.on_hand * 10) / 10} on hand`;
      return { text: pre + count, level: supplyLevel(s), title: `${Math.round(s.on_hand * 10) / 10} tablets on hand` };
    });
    for (const s of mine) {
      for (const a of supplyAlerts(med, s).filter((a) => a.text.includes('script'))) {
        const nm = mine.length > 1 ? `${supplyName(s, med)} · ` : '';
        out.push({ text: nm + a.text[0].toUpperCase() + a.text.slice(1), level: a.level, title: 'Supply & scripts' });
      }
    }
    return out;
  }

  // Per-row actions (edit / pause / delete) live in a 3-dot menu so each med fits
  // on a single condensed row. Only one menu is open at a time.
  let openMenuId = $state<number | null>(null);

  // 3-dot menus are drawn fixed over the page (see $lib/menuPosition) so the card's
  // clipping can't cut them off; any scroll closes the open one rather than leaving it
  // floating away from its row.
  let menuPos = $state<MenuPos>({ top: 0, right: 0, up: false });
  function toggleMenu(id: number, e: MouseEvent) {
    if (openMenuId === id) { openMenuId = null; return; }
    menuPos = menuPosFor(e.currentTarget as HTMLElement);
    openMenuId = id;
  }

  onMount(async () => {
    await Promise.all([loadAll(), loadNote()]);
    loading = false;
  });

  async function loadAll() {
    try {
      const [meds, sched, hist, doses, all, morningTime, eveningTime, due, pendingSteps] = await Promise.all([
        invoke<any[]>('list_medications'),
        invoke<any[]>('get_medication_schedule', { medicationId: null }),
        invoke<any[]>('get_medication_history', { medicationId: null }),
        invoke<any[]>('get_doses_for_date', { date: selectedDate }),
        invoke<any[]>('get_all_doses'),
        invoke<string | null>('get_db_setting', { key: 'morning_bulk_time' }),
        invoke<string | null>('get_db_setting', { key: 'evening_bulk_time' }),
        invoke<MedicationDue[]>('list_medication_due'),
        invoke<MedicationStep[]>('list_medication_steps'),
      ]);
      medications = meds;
      schedule = sched;
      history = hist;
      todayDoses = doses;
      allDoses = all;
      medDue = due;
      steps = pendingSteps;
      dbMorningTime = morningTime || '07:00';
      dbEveningTime = eveningTime || '20:00';
    } catch (e) {
      console.error('Error loading meds:', e);
    }
    await loadSupplies();
  }

  function isOccasional(m: any): boolean {
    return m.med_type === 'occasional' || m.category === 'PRN';
  }
  // The due schedule for a med (upcoming included), if it has a repeat configured.
  function dueFor(medId: number): MedicationDue | undefined {
    return medDue.find((d) => d.medication_id === medId);
  }
  async function loadDue() {
    try { medDue = await invoke<MedicationDue[]>('list_medication_due'); } catch (e) { console.error('Error loading due meds:', e); }
  }
  // Latest real dose date for a med (0-amount rows are skipped doses, not taken).
  function lastDoseFor(medId: number): string | null {
    let last: string | null = null;
    for (const d of allDoses) {
      if (d.medication_id !== medId) continue;
      if (!(d.dose_amount == null || d.dose_amount > 0)) continue;
      if (!last || d.log_date > last) last = d.log_date;
    }
    return last;
  }
  // Live "Next due …" under the repeat inputs (same arithmetic as Rust `add_repeat`).
  let addPreview = $derived.by(() => {
    if (nm.type !== 'regular' || !nm.repeatEvery.trim()) return '';
    const n = parseInt(nm.repeatEvery.trim(), 10);
    if (!(n > 0)) return 'Enter a whole number of days/weeks/months';
    const base = repeatBase(nm.repeatAnchor, null);
    if (!base) return 'Set a last dose / start date';
    const next = addRepeat(base, n, nm.repeatUnit);
    return next ? `Next due ${formatDateLong(next)}` : '';
  });
  let editPreview = $derived.by(() => {
    if (editId == null) return '';
    if (!edit.repeatEvery.trim()) return 'No reminder — daily meds use the quick-add buttons';
    const n = parseInt(edit.repeatEvery.trim(), 10);
    if (!(n > 0)) return 'Enter a whole number of days/weeks/months';
    const base = repeatBase(edit.repeatAnchor, lastDoseFor(editId));
    if (!base) return 'Set a last dose / start date';
    const next = addRepeat(base, n, edit.repeatUnit);
    return next ? `Next due ${formatDateLong(next)}` : '';
  });

  // ── Planned dose changes (step up / down / cease) ──
  let planId = $state<number | null>(null);
  let newStep = $state({ change_date: today, action: 'dose', new_dose: '', note: '' });
  function stepsFor(medId: number): MedicationStep[] {
    return steps
      .filter((s) => s.medication_id === medId)
      .sort((a, b) => a.change_date.localeCompare(b.change_date) || a.id - b.id);
  }
  // The one to show on the row: overdue first, then due, then the nearest upcoming.
  function nextStep(medId: number): MedicationStep | undefined {
    const mine = stepsFor(medId);
    return mine.find((s) => s.status === 'overdue') ?? mine.find((s) => s.status === 'due') ?? mine[0];
  }
  // Anything needing attention today: a repeat dose OR a planned dose change.
  function attentionStatus(medId: number): 'overdue' | 'due' | null {
    const d = dueFor(medId);
    if (d?.status === 'overdue' || steps.some((s) => s.medication_id === medId && s.status === 'overdue')) return 'overdue';
    if (d?.status === 'due' || steps.some((s) => s.medication_id === medId && s.status === 'due')) return 'due';
    return null;
  }
  async function loadSteps() {
    try { steps = await invoke<MedicationStep[]>('list_medication_steps'); } catch (e) { console.error('Error loading dose plan:', e); }
  }
  function openPlan(medId: number) {
    openId = null;
    supplyId = null;
    manageScheduleId = null;
    planId = planId === medId ? null : medId;
    newStep = { change_date: today, action: 'dose', new_dose: '', note: '' };
  }
  function parseStepDose(step: { action: string; new_dose: unknown }): number | null {
    if (step.action !== 'dose') return null;
    const n = parseFloat(String(step.new_dose ?? '').trim());
    return Number.isFinite(n) && n > 0 ? n : null;
  }
  async function addStep(medId: number) {
    if (!newStep.change_date) { showToast('Pick a change date', 'error'); return; }
    const dose = parseStepDose(newStep);
    if (newStep.action === 'dose' && dose == null) { showToast('Enter the new dose', 'error'); return; }
    try {
      await invoke('add_medication_step', {
        medicationId: medId,
        changeDate: newStep.change_date,
        action: newStep.action,
        newDose: dose,
        note: newStep.note.trim() || null,
      });
      newStep = { change_date: today, action: 'dose', new_dose: '', note: '' };
      await loadSteps();
      showToast('Planned change added');
    } catch (e) {
      showToast(`Couldn't add the change: ${e}`, 'error');
    }
  }
  async function saveStep(st: MedicationStep) {
    const dose = parseStepDose(st);
    if (st.action === 'dose' && dose == null) { showToast('Enter the new dose', 'error'); return; }
    try {
      await invoke('update_medication_step', {
        id: st.id,
        changeDate: st.change_date,
        action: st.action,
        newDose: dose,
        note: (st.note ?? '').trim() || null,
      });
      await loadSteps();
      showToast('Planned change saved');
    } catch (e) {
      showToast(`Couldn't save the change: ${e}`, 'error');
    }
  }
  async function applyStep(st: MedicationStep) {
    try {
      const banner = await invoke<string | null>('apply_medication_step', { id: st.id });
      if (st.action === 'cease') planId = null;
      await Promise.all([loadAll(), loadSupplies()]);
      showToast(banner ?? `${st.medication_name} marked done`);
    } catch (e) {
      showToast(`Couldn't apply the change: ${e}`, 'error');
    }
  }
  async function removeStep(st: MedicationStep) {
    await invoke('delete_medication_step', { id: st.id });
    await loadSteps();
    showToast('Planned change removed');
  }
  // Ceased meds drop off the regular/occasional lists into their own section.
  let regularMeds = $derived(medications.filter((m) => !isOccasional(m) && m.active));
  let occasionalMeds = $derived(medications.filter((m) => isOccasional(m) && m.active));
  let ceasedMeds = $derived(medications.filter((m) => !m.active));

  function slotsFor(medId: number): any[] {
    return schedule.filter((s) => s.medication_id === medId).sort((a, b) => a.sort_order - b.sort_order);
  }

  // Open the dose form pre-filled from a schedule slot (or the med's own default).
  function openDose(med: any, slot: any | null) {
    openId = med.id;
    const now = new Date();
    const nowStr = String(now.getHours()).padStart(2, '0') + ':' + String(now.getMinutes()).padStart(2, '0');
    const amount = slot?.dose_amount ?? med.default_dose;
    const time = slot?.time_of_day ?? med.default_time ?? nowStr;
    const strengths = strengthSupplies(supplies, med);
    if (strengths.length > 1) {
      const tabletCounts = defaultTabletSplit(amount, strengths);
      const total = tabletsTotalAmount(tabletCounts, strengths);
      dosing[med.id] = { amount: total > 0 ? String(total) : '', time, tabletCounts };
    } else {
      dosing[med.id] = { amount: amount != null ? String(amount) : '', time, tabletCounts: null };
    }
  }

  function cancelDose() { openId = null; }

  async function saveDose(medId: number) {
    const d = dosing[medId];
    if (!d) return;
    const strengths = medStrengths(medId);
    const hasTablets = d.tabletCounts != null && strengths.length > 1;
    const amount = hasTablets
      ? tabletsTotalAmount(d.tabletCounts!, strengths)
      : (d.amount ? parseFloat(d.amount) : null);
    if (hasTablets && !(amount && amount > 0)) {
      showToast('Pick at least one tablet to log', 'error');
      return;
    }
    await invoke('upsert_dose', {
      dose: {
        medication_id: medId,
        log_date: selectedDate,
        time_taken: d.time || null,
        dose_amount: amount,
        notes: null,
        tablet_counts: hasTablets ? serializeTabletCounts(d.tabletCounts!) : null,
      },
    });
    openId = null;
    [todayDoses, allDoses] = await Promise.all([
      invoke<any[]>('get_doses_for_date', { date: selectedDate }),
      invoke<any[]>('get_all_doses'),
    ]);
    loadSupplies();
    loadDue();
    showToast('Dose logged');
  }

  async function deleteDose(medId: number, time: string) {
    await invoke('delete_dose', { medicationId: medId, logDate: selectedDate, timeTaken: time });
    [todayDoses, allDoses] = await Promise.all([
      invoke<any[]>('get_doses_for_date', { date: selectedDate }),
      invoke<any[]>('get_all_doses'),
    ]);
    loadSupplies();
    loadDue();
  }

  async function addMedication() {
    if (!nm.name.trim()) return;
    let repeatEvery: number | null = null;
    let repeatUnit: string | null = null;
    let repeatAnchor: string | null = null;
    if (nm.type === 'regular' && nm.repeatEvery.trim()) {
      const n = parseInt(nm.repeatEvery.trim(), 10);
      if (!(n > 0)) { showToast('Repeat must be a whole number of days/weeks/months', 'error'); return; }
      repeatEvery = n;
      repeatUnit = nm.repeatUnit;
      repeatAnchor = nm.repeatAnchor || null;
    }
    await invoke('create_medication', {
      name: nm.name.trim(),
      shortCode: null,
      defaultDose: nm.dose ? parseFloat(nm.dose) : null,
      doseUnit: nm.unit || 'mg',
      category: null,
      defaultTime: nm.time || null,
      medType: nm.type,
      repeatEvery,
      repeatUnit,
      repeatAnchor,
    });
    nm = { name: '', dose: '', unit: 'mg', time: '', type: 'regular', repeatEvery: '', repeatUnit: 'week', repeatAnchor: today };
    showAddMed = false;
    await loadAll();
    showToast('Medication added');
  }

  function startEdit(med: any) {
    editId = med.id;
    edit = {
      name: med.name,
      dose: med.default_dose != null ? String(med.default_dose) : '',
      unit: med.dose_unit || 'mg',
      time: med.default_time || '',
      type: isOccasional(med) ? 'occasional' : 'regular',
      repeatEvery: med.repeat_every != null ? String(med.repeat_every) : '',
      repeatUnit: med.repeat_unit || 'week',
      repeatAnchor: med.repeat_anchor || '',
    };
  }

  async function saveEdit(medId: number) {
    const dose = edit.dose.trim();
    const everyRaw = edit.repeatEvery.trim();
    const every = everyRaw ? parseInt(everyRaw, 10) : null;
    if (everyRaw && !(every && every > 0)) {
      showToast('Repeat must be a whole number of days/weeks/months', 'error');
      return;
    }
    const banner = await invoke<string | null>('update_medication', {
      id: medId,
      name: edit.name.trim() || null,
      defaultDose: dose ? parseFloat(dose) : null,
      clearDose: dose === '',   // emptying the field clears the saved dose
      doseUnit: edit.unit || null,
      defaultTime: edit.time || null,
      medType: edit.type,
      // A blank repeat interval clears the schedule (and its unit/anchor).
      repeatEvery: every,
      repeatUnit: every ? edit.repeatUnit : null,
      repeatAnchor: every ? (edit.repeatAnchor || null) : null,
      clearRepeat: !every,
    });
    editId = null;
    await loadAll();
    showToast(banner ?? 'Medication updated');
  }

  // ── Schedule slot management ──
  function startManageSchedule(medId: number) {
    manageScheduleId = medId;
    newSlot = { label: '', dose_amount: '', time_of_day: '', bulk_routine: null };
  }

  async function updateSlot(slot: any) {
    await invoke('update_schedule_item', {
      id: slot.id,
      label: slot.label || null,
      doseAmount: slot.dose_amount ? parseFloat(slot.dose_amount) : null,
      timeOfDay: slot.time_of_day || null,
      bulkRoutine: slot.bulk_routine || null,
    });
    schedule = await invoke('get_medication_schedule', { medicationId: null });
    showToast('Button updated');
  }

  async function addSlot(medId: number) {
    await invoke('add_schedule_item', {
      medicationId: medId,
      label: newSlot.label || null,
      doseAmount: newSlot.dose_amount ? parseFloat(newSlot.dose_amount) : null,
      timeOfDay: newSlot.time_of_day || null,
      bulkRoutine: null,
    });
    newSlot = { label: '', dose_amount: '', time_of_day: '', bulk_routine: null };
    schedule = await invoke('get_medication_schedule', { medicationId: null });
    showToast('Button added');
  }

  async function deleteSlot(slotId: number) {
    await invoke('delete_schedule_item', { id: slotId });
    schedule = await invoke('get_medication_schedule', { medicationId: null });
  }

  // Sub-label under a med name: "usual 5mg · 08:00", omitting absent parts so a
  // cleared dose leaves no stray text.
  function medDetail(med: any): string {
    const parts: string[] = [];
    if (med.default_dose != null) parts.push(`usual ${med.default_dose}${med.dose_unit || 'mg'}`);
    if (med.default_time) parts.push(med.default_time);
    if (med.repeat_every != null && med.repeat_unit) parts.push(repeatLabel(med.repeat_every, med.repeat_unit));
    return parts.join(' · ');
  }

  async function toggleActive(med: any) {
    const banner = await invoke<string | null>('update_medication', { id: med.id, active: !med.active });
    await loadAll();
    if (banner) showToast(banner);
  }

  async function removeMed(med: any) {
    const ok = await confirmAction({
      title: `Delete ${med.name}?`,
      message: 'This removes the medication and all its logged doses. This cannot be undone.',
      confirmLabel: 'Delete',
    });
    if (!ok) return;
    await invoke('delete_medication', { id: med.id });
    await loadAll();
    showToast(`${med.name} deleted`);
  }

  // ── History editing (dates / notes on started/ceased entries) ──
  function startHistEdit(h: any) {
    histEditId = h.id;
    histEdit = { event_date: h.event_date, detail: h.detail ?? '', hide: !!h.hide_from_timeline };
  }
  async function saveHistEdit(id: number) {
    await invoke('update_medication_history', {
      id,
      eventDate: histEdit.event_date || null,
      detail: histEdit.detail || null,
      hideFromTimeline: histEdit.hide,
    });
    histEditId = null;
    history = await invoke('get_medication_history', { medicationId: null });
    showToast('History updated');
  }
  async function deleteHist(id: number) {
    const ok = await confirmAction({
      title: 'Delete history entry?',
      message: 'This removes this started/ceased record from the medication history.',
      confirmLabel: 'Delete',
    });
    if (!ok) return;
    await invoke('delete_medication_history', { id });
    history = await invoke('get_medication_history', { medicationId: null });
  }

  // ── Bulk Add Routines ──
  let dbMorningTime = $state('07:00');
  let dbEveningTime = $state('20:00');
  let editBulkId = $state<string | null>(null);
  let editBulkTime = $state('');
  
  let useBulkId = $state<string | null>(null);
  let useBulkTime = $state('');
  let useBulkSlots = $state<any[]>([]);

  function startEditBulk(routine: string) {
    editBulkId = routine;
    editBulkTime = routine === 'Morning' ? dbMorningTime : dbEveningTime;
  }

  async function saveEditBulk(routine: string) {
    await invoke('save_db_setting', {
      key: routine === 'Morning' ? 'morning_bulk_time' : 'evening_bulk_time',
      value: editBulkTime,
    });
    if (routine === 'Morning') dbMorningTime = editBulkTime;
    if (routine === 'Evening') dbEveningTime = editBulkTime;
    editBulkId = null;
    showToast('Bulk routine updated');
  }

  async function toggleSlotRoutine(slot: any, routine: string, active: boolean) {
    slot.bulk_routine = active ? routine : null;
    await invoke('update_schedule_item', {
      id: slot.id,
      label: slot.label || null,
      doseAmount: slot.dose_amount ? parseFloat(slot.dose_amount) : null,
      timeOfDay: slot.time_of_day || null,
      bulkRoutine: slot.bulk_routine,
    });
    schedule = await invoke('get_medication_schedule', { medicationId: null });
  }

  function startUseBulk(routine: string) {
    useBulkId = routine;
    useBulkTime = routine === 'Morning' ? dbMorningTime : dbEveningTime;
    // Combine multiple schedule slots for the same medication in one routine into a
    // single dose (e.g. an 8 mg and 4 mg Candesartan button -> one 12 mg dose, instead
    // of the second upsert overwriting the first at the same timestamp).
    const grouped = new Map<number, { medication_id: number; amount: number | null }>();
    for (const s of schedule.filter((x) => x.bulk_routine === routine)) {
      const med = getMed(s.medication_id);
      const amt = s.dose_amount ?? med?.default_dose ?? null;
      const existing = grouped.get(s.medication_id);
      if (existing) {
        if (amt != null) existing.amount = (existing.amount ?? 0) + Number(amt);
      } else {
        grouped.set(s.medication_id, { medication_id: s.medication_id, amount: amt != null ? Number(amt) : null });
      }
    }
    useBulkSlots = [...grouped.values()].map((g) => {
      const strengths = medStrengths(g.medication_id);
      if (strengths.length > 1) {
        const tabletCounts = defaultTabletSplit(g.amount, strengths);
        const total = tabletsTotalAmount(tabletCounts, strengths);
        return { medication_id: g.medication_id, checked: true, logAmount: total > 0 ? String(total) : '', tabletCounts };
      }
      return { medication_id: g.medication_id, checked: true, logAmount: g.amount != null ? String(g.amount) : '', tabletCounts: null };
    });
  }

  async function logBulk(routine: string) {
    const toLog = useBulkSlots.filter((s) => {
      if (!s.checked) return false;
      if (s.tabletCounts) return tabletsTotalAmount(s.tabletCounts, medStrengths(s.medication_id)) > 0;
      return true;
    });
    if (toLog.length === 0) {
      showToast('No doses selected to log', 'error');
      return;
    }
    for (const slot of toLog) {
      const strengths = medStrengths(slot.medication_id);
      const hasTablets = slot.tabletCounts != null && strengths.length > 1;
      const amount = hasTablets
        ? tabletsTotalAmount(slot.tabletCounts, strengths)
        : (slot.logAmount ? parseFloat(slot.logAmount) : null);
      await invoke('upsert_dose', {
        dose: {
          medication_id: slot.medication_id,
          log_date: selectedDate,
          time_taken: useBulkTime || null,
          dose_amount: amount,
          notes: null,
          tablet_counts: hasTablets ? serializeTabletCounts(slot.tabletCounts) : null,
        },
      });
    }
    useBulkId = null;
    [todayDoses, allDoses] = await Promise.all([
      invoke<any[]>('get_doses_for_date', { date: selectedDate }),
      invoke<any[]>('get_all_doses'),
    ]);
    loadSupplies();
    loadDue();
    showToast(`${toLog.length} ${toLog.length === 1 ? 'dose' : 'doses'} logged`);
  }

  function getMedName(medId: number): string {
    return medications.find((m) => m.id === medId)?.name ?? '';
  }
  function getMedUnit(medId: number): string {
    return medications.find((m) => m.id === medId)?.dose_unit ?? 'mg';
  }

  const MED_COLORS = ['--accent', '--peri', '--amber', '--red', '--teal', '--purple', '--pink', '--lime', '--coral', '--sky'];
  function medColor(medId: number): string {
    return MED_COLORS[medId % MED_COLORS.length];
  }

  // ── Collapsible dose history: months → weeks → days, all collapsed by default ──
  const MONTH_NAMES = ['January', 'February', 'March', 'April', 'May', 'June',
    'July', 'August', 'September', 'October', 'November', 'December'];
  function monthLabel(key: string): string {
    const [y, m] = key.split('-').map(Number);
    return `${MONTH_NAMES[m - 1]} ${y}`;
  }
  function getWeekStart(dateStr: string): string {
    // Week starts on Monday (Mon→0 … Sun→6), matching the Work page.
    const mondayOffset = (weekdayIndex(dateStr) + 6) % 7;
    return shiftISO(dateStr, -mondayOffset);
  }

  // allDoses arrives newest-first (log_date DESC, time DESC); insertion order into
  // the Maps preserves that, so months/weeks/days all read most-recent first.
  let doseHistory = $derived.by(() => {
    const months = new Map<string, Map<string, Map<string, any[]>>>();
    for (const d of allDoses) {
      const mKey = d.log_date.slice(0, 7);
      const wKey = getWeekStart(d.log_date);
      if (!months.has(mKey)) months.set(mKey, new Map());
      const weeks = months.get(mKey)!;
      if (!weeks.has(wKey)) weeks.set(wKey, new Map());
      const days = weeks.get(wKey)!;
      if (!days.has(d.log_date)) days.set(d.log_date, []);
      days.get(d.log_date)!.push(d);
    }
    const countDoses = (days: Map<string, any[]>) =>
      [...days.values()].reduce((t, ds) => t + ds.length, 0);
    return [...months.entries()].map(([mKey, weeks]) => ({
      key: mKey,
      label: monthLabel(mKey),
      count: [...weeks.values()].reduce((s, days) => s + countDoses(days), 0),
      weeks: [...weeks.entries()].map(([wKey, days]) => ({
        weekStart: wKey,
        count: countDoses(days),
        days: [...days.entries()].map(([date, doses]) => ({ date, doses })),
      })),
    }));
  });

  let openMonths = $state<Record<string, boolean>>({});
  let openWeeks = $state<Record<string, boolean>>({});
  let openDays = $state<Record<string, boolean>>({});
  function toggleOpen(map: Record<string, boolean>, key: string) { map[key] = !map[key]; }

  let eventMeta: Record<string, { label: string; style: string }> = {
    started: { label: 'Started', style: 'color:var(--accent-fg);background:var(--accent-soft);' },
    added: { label: 'Added', style: 'color:var(--sky);background:var(--sky-soft);' },
    ceased: { label: 'Ceased', style: 'color:var(--red-fg);background:var(--red-soft);' },
    reactivated: { label: 'Restarted', style: 'color:var(--peri);background:var(--peri-soft);' },
    dose_changed: { label: 'Dose changed', style: 'color:var(--amber-fg);background:var(--amber-soft);' },
    repeat_changed: { label: 'Repeat changed', style: 'color:var(--sky);background:var(--sky-soft);' },
  };
</script>

<svelte:window onscrollcapture={() => { if (openMenuId !== null) openMenuId = null; }} onresize={() => { if (openMenuId !== null) openMenuId = null; }} />

<div class="page-header">
  <div>
    <div class="page-title">Medication</div>
    <div class="page-subtitle">Regular &amp; occasional meds, doses &amp; history</div>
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
      {#if selectedDate !== today}
        <button class="today-btn" onclick={goToday}>Today</button>
      {/if}
    </div>
    <button class="add-med-btn" onclick={() => showAddMed = !showAddMed}>
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
      Add medication
    </button>
  </div>
</div>

{#if showAddMed}
  <div class="add-form">
    <div class="card-heading">New medication</div>
    <div class="add-form-grid">
      <div class="text-field grow">
        <label for="nm-name">Name</label>
        <input id="nm-name" bind:value={nm.name} placeholder="e.g. Sumatriptan" />
      </div>
      <div class="text-field">
        <label for="nm-dose">Dose</label>
        <input id="nm-dose" bind:value={nm.dose} placeholder="50" class="center-input" />
      </div>
      <div class="text-field">
        <label for="nm-unit">Unit</label>
        <input id="nm-unit" bind:value={nm.unit} placeholder="mg" class="center-input" />
      </div>
      <div class="text-field">
        <label for="nm-time">Usual time</label>
        <input id="nm-time" type="time" bind:value={nm.time} class="center-input" />
      </div>
      <div class="seg-field" role="radiogroup" aria-label="Medication type">
        <div class="seg-control">
          <button class="seg-btn" class:active={nm.type === 'regular'} onclick={() => nm.type = 'regular'}>Regular</button>
          <button class="seg-btn" class:active={nm.type === 'occasional'} onclick={() => nm.type = 'occasional'}>Occasional</button>
        </div>
      </div>
      {#if nm.type === 'regular'}
        <div class="text-field repeat-field">
          <label for="nm-repeat">Repeats (optional)</label>
          <div class="repeat-line">
            <span class="repeat-word">every</span>
            <input id="nm-repeat" class="center-input repeat-every" inputmode="numeric" placeholder="—" bind:value={nm.repeatEvery} aria-label="Repeat every N" />
            <select class="repeat-select" bind:value={nm.repeatUnit} aria-label="Repeat unit">
              <option value="day">days</option>
              <option value="week">weeks</option>
              <option value="month">months</option>
            </select>
            <span class="repeat-word">from</span>
            <input type="date" bind:value={nm.repeatAnchor} aria-label="Last dose or starting date" />
          </div>
          {#if addPreview}<span class="repeat-preview">{addPreview}</span>{/if}
        </div>
      {/if}
      <button class="save-med-btn" onclick={addMedication}>Save</button>
      <button class="cancel-med-btn" onclick={() => { showAddMed = false; nm = { name: '', dose: '', unit: 'mg', time: '', type: 'regular', repeatEvery: '', repeatUnit: 'week', repeatAnchor: today }; }}>Cancel</button>
    </div>
  </div>
{/if}

{#if loading}
  <p class="loading-text">Loading...</p>
{:else}
  {#if openMenuId !== null}
    <button class="menu-backdrop" onclick={() => openMenuId = null} aria-label="Close menu" tabindex="-1"></button>
  {/if}
{#snippet tabletPicker(medId: number, counts: Record<number, number>, onTotal: (amt: string) => void)}
  {@const strengths = medStrengths(medId)}
  {@const unit = getMedUnit(medId)}
  {@const total = tabletsTotalAmount(counts, strengths)}
  <div class="tablet-picker">
    {#each strengths as s, i (s.id)}
      {#if i > 0}<span class="tab-plus">+</span>{/if}
      <div class="tab-stepper" title={supplyName(s, getMed(medId))}>
        <button type="button" class="tab-step" onclick={() => stepTablet(counts, s.id, -1, strengths, onTotal)} aria-label="Fewer {s.strength}{unit} tablets">−</button>
        <input
          class="tab-count"
          inputmode="decimal"
          value={counts[s.id] ?? 0}
          onchange={(e) => setTabletInput(counts, s.id, e.currentTarget.value, strengths, onTotal)}
          aria-label="{s.strength}{unit} tablet count"
        />
        <button type="button" class="tab-step" onclick={() => stepTablet(counts, s.id, 1, strengths, onTotal)} aria-label="More {s.strength}{unit} tablets">+</button>
        <span class="tab-str">× {s.strength}{unit}</span>
      </div>
    {/each}
    <span class="tab-eq">= <strong>{total}</strong> {unit}</span>
  </div>
{/snippet}

{#snippet bulkRoutinePanel(routine: 'Morning' | 'Evening')}
  <div class="med-row">
    <div class="med-info"><span class="med-name" style="background:var(--inset);">{routine}</span></div>
    <div class="dose-buttons">
      <button class="slot-btn" onclick={() => startUseBulk(routine)}>Log {routine} Doses</button>
    </div>
    <div class="med-menu">
      <button class="icon-btn menu-trigger" onclick={() => startEditBulk(routine)} aria-label="Edit routine">
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
      </button>
    </div>
  </div>
  {#if editBulkId === routine}
    <div class="schedule-edit">
      <div class="schedule-header" style="display:flex; justify-content:space-between; align-items:center;">
        <span>Configure {routine} Routine</span>
        <div style="display:flex; align-items:center; gap:8px;">
          <span class="dose-label" style="text-transform:none;">Default time</span>
          <input type="time" bind:value={editBulkTime} class="edit-sm wide" />
        </div>
      </div>
      <div class="routine-hint">Two buttons for the same medication combine into one dose. Meds with multiple tablet strengths in Supply &amp; scripts let you pick each tablet when logging.</div>
      {#each schedule as slot}
        <div class="schedule-slot-row">
          <input type="checkbox" checked={slot.bulk_routine === routine} onchange={(e) => toggleSlotRoutine(slot, routine, e.currentTarget.checked)} style="margin-right:8px;" />
          <span style="font-size:13px; font-weight:600; color:var(--tp); min-width:120px;">{getMedName(slot.medication_id)}</span>
          <span style="font-size:12px; color:var(--ts);">{slot.label ?? 'Dose'}{slot.dose_amount != null ? ` ${slot.dose_amount}${getMedUnit(slot.medication_id)}` : ''}</span>
        </div>
      {/each}
      <div class="schedule-actions">
        <button class="dose-save" onclick={() => saveEditBulk(routine)}>Save Configuration</button>
        <button class="dose-cancel" onclick={() => editBulkId = null}>Cancel</button>
      </div>
    </div>
  {/if}
  {#if useBulkId === routine}
    <div class="dose-inline">
      <span class="dose-label">Logging {routine} Doses</span>
      {#each useBulkSlots as slot}
        {@const strengths = medStrengths(slot.medication_id)}
        {@const hint = !slot.tabletCounts ? fractionalSingleHint(parseFloat(slot.logAmount), strengths, getMed(slot.medication_id)) : null}
        <div class="bulk-dose-item">
          <div class="schedule-slot-row" style="width:100%;">
            <input type="checkbox" bind:checked={slot.checked} style="margin-right:8px;" />
            <span style="font-size:13px; font-weight:600; color:var(--tp); min-width:120px;">{getMedName(slot.medication_id)}</span>
            {#if slot.tabletCounts && strengths.length > 1}
              <div style="margin-left:auto;">
                {@render tabletPicker(slot.medication_id, slot.tabletCounts, (amt) => { slot.logAmount = amt; })}
              </div>
            {:else}
              <input bind:value={slot.logAmount} class="dose-input" style="margin-left:auto;" />
              <span class="dose-unit">{getMedUnit(slot.medication_id)}</span>
            {/if}
          </div>
          {#if hint}
            <div class="split-hint">
              Counts as {hint} — <button type="button" class="inline-link" onclick={() => openSupplyFor(slot.medication_id)}>add another tablet strength in Supply &amp; scripts</button> to combine tablets.
            </div>
          {/if}
        </div>
      {/each}
      <div class="schedule-slot-row" style="width:100%; border-top:1px solid var(--border); padding-top:12px; margin-top:8px;">
        <span class="dose-label">Time</span>
        <input type="time" bind:value={useBulkTime} class="dose-input wide" />
        <button class="dose-save" style="margin-left:auto;" onclick={() => logBulk(routine)}>Add these medications</button>
        <button class="dose-cancel" onclick={() => useBulkId = null}>Cancel</button>
      </div>
    </div>
  {/if}
{/snippet}

<div class="med-layout">
    <div class="med-list-card">
      <div class="section-divider">Typical doses - quick add</div>
      {@render bulkRoutinePanel('Morning')}
      {@render bulkRoutinePanel('Evening')}

      {#each [{ label: 'Regular', meds: regularMeds }, { label: 'Occasional', meds: occasionalMeds }, { label: 'Ceased', meds: ceasedMeds }] as section}
        {#if section.label !== 'Ceased' || section.meds.length > 0}
        <div class="section-divider">{section.label}</div>
        {#if section.meds.length === 0}
          <div class="section-empty">No {section.label.toLowerCase()} medications.</div>
        {/if}
        {#each section.meds as med}
          {@const due = dueFor(med.id)}
          {@const plan = nextStep(med.id)}
          {#if editId === med.id}
            <div class="med-edit">
              <input class="edit-name" bind:value={edit.name} placeholder="Name" />
              <input class="edit-sm" bind:value={edit.dose} placeholder="Dose" />
              <input class="edit-sm" bind:value={edit.unit} placeholder="mg" />
              <input class="edit-sm" type="time" bind:value={edit.time} />
              <div class="seg-control sm">
                <button class="seg-btn" class:active={edit.type === 'regular'} onclick={() => edit.type = 'regular'}>Reg</button>
                <button class="seg-btn" class:active={edit.type === 'occasional'} onclick={() => edit.type = 'occasional'}>Occ</button>
              </div>
              {#if edit.type === 'regular'}
                <div class="repeat-edit-row">
                  <span class="repeat-word">Repeat every</span>
                  <input class="edit-sm" inputmode="numeric" placeholder="—" bind:value={edit.repeatEvery} aria-label="Repeat every N" />
                  <select class="edit-sm repeat-select" bind:value={edit.repeatUnit} aria-label="Repeat unit">
                    <option value="day">days</option>
                    <option value="week">weeks</option>
                    <option value="month">months</option>
                  </select>
                  <span class="repeat-word">from</span>
                  <input class="edit-sm wide" type="date" bind:value={edit.repeatAnchor} aria-label="Last dose or starting date" />
                  {#if editPreview}<span class="repeat-preview">{editPreview}</span>{/if}
                </div>
              {/if}
              <button class="dose-save" onclick={() => saveEdit(med.id)}>Save</button>
              <button class="dose-cancel" onclick={() => editId = null}>Cancel</button>
            </div>
          {:else}
            <div
              class="med-row two-line"
              class:dimmed={!med.active}
              class:menu-open={openMenuId === med.id}
              class:due-today={med.active && attentionStatus(med.id) === 'due'}
              class:overdue={med.active && attentionStatus(med.id) === 'overdue'}
            >
              <div class="med-line">
                <div class="med-info">
                  <span class="med-name" style={med.active ? `background:var(${medColor(med.id)}-soft);` : ''}>{med.name}</span>
                  {#if med.active && due}
                    {#if due.status === 'upcoming'}
                      <span class="due-badge upcoming" title={`${repeatLabel(due.repeat_every, due.repeat_unit)} · last counted from ${formatDate(due.base_date)}`}>{dueBadgeText(due)}</span>
                    {:else}
                      <button class="due-badge {due.status}" onclick={() => openDose(med, null)} title={`Log this dose (${repeatLabel(due.repeat_every, due.repeat_unit)})`}>{dueBadgeText(due)}</button>
                    {/if}
                  {/if}
                  {#if med.active && plan}
                    <button
                      class="due-badge {plan.status}"
                      onclick={() => openPlan(med.id)}
                      title={`Dose plan · ${stepTimingText(plan)}${plan.note ? ` · ${plan.note}` : ''}`}
                    >{stepBadgeText(plan)}</button>
                  {/if}
                  {#if medDetail(med)}<div class="med-detail">{medDetail(med)}</div>{/if}
                  {#if !med.active}<span class="ceased-badge">Ceased</span>{/if}
                </div>
                <div class="med-menu">
                  <button class="icon-btn menu-trigger" onclick={(e) => toggleMenu(med.id, e)} aria-label="More actions" aria-haspopup="menu" aria-expanded={openMenuId === med.id}>
                    <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor"><circle cx="12" cy="5" r="1.7"/><circle cx="12" cy="12" r="1.7"/><circle cx="12" cy="19" r="1.7"/></svg>
                  </button>
                  {#if openMenuId === med.id}
                    <div class="menu-pop" role="menu" style={menuStyle(menuPos)}>
                      <button class="menu-item" role="menuitem" onclick={() => { startEdit(med); openMenuId = null; }}>
                        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
                        Edit
                      </button>
                      <button class="menu-item" role="menuitem" onclick={() => { toggleActive(med); openMenuId = null; }}>
                        {#if med.active}
                          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="5" width="4" height="14" rx="1"/><rect x="14" y="5" width="4" height="14" rx="1"/></svg>
                          Cease
                        {:else}
                          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 4l14 8-14 8Z"/></svg>
                          Restart
                        {/if}
                      </button>
                      {#if med.active}
                        <button class="menu-item" role="menuitem" onclick={() => { supplyId = med.id; openMenuId = null; }}>
                          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="7" y="3" width="10" height="4" rx="1"/><rect x="5" y="7" width="14" height="14" rx="2"/><path d="M9 14h6"/></svg>
                          Supply &amp; scripts
                        </button>
                        <button class="menu-item" role="menuitem" onclick={() => { startManageSchedule(med.id); openMenuId = null; }}>
                          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><rect x="3" y="3" width="18" height="18" rx="2" ry="2"/><line x1="12" y1="8" x2="12" y2="16"/><line x1="8" y1="12" x2="16" y2="12"/></svg>
                          Manage buttons
                        </button>
                        <button class="menu-item" role="menuitem" onclick={() => { if (planId !== med.id) openPlan(med.id); openMenuId = null; }}>
                          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M8 2v4M16 2v4M3 10h18"/><rect x="3" y="4" width="18" height="18" rx="2"/><path d="M8 15h8M12 11v8"/></svg>
                          Dose plan
                        </button>
                      {/if}
                      <button class="menu-item danger" role="menuitem" onclick={() => { removeMed(med); openMenuId = null; }}>
                        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg>
                        Delete
                      </button>
                    </div>
                  {/if}
                </div>
              </div>
              {#if med.active}
                <div class="med-line second">
                  <div class="dose-buttons">
                    {#each slotsFor(med.id) as slot}
                      <button class="slot-btn" onclick={() => openDose(med, slot)}>
                        {slot.label ?? slot.time_of_day ?? 'Dose'}{slot.dose_amount != null ? ` ${slot.dose_amount}${med.dose_unit || 'mg'}` : ''}
                      </button>
                    {/each}
                    <button class="add-dose-btn" onclick={() => openDose(med, null)} aria-label="Log a dose" title="Log a dose">
                      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M12 5v14M5 12h14"/></svg>
                    </button>
                  </div>
                  {#if supplyBadges(med).length}
                    <div class="supply-badges">
                      {#each supplyBadges(med) as b}
                        <button class="supply-badge {b.level}" onclick={() => supplyId = supplyId === med.id ? null : med.id} title={b.title}>{b.text}</button>
                      {/each}
                    </div>
                  {/if}
                </div>
              {/if}
            </div>
            {#if openId === med.id}
              {@const strengths = medStrengths(med.id)}
              {@const hint = !dosing[med.id].tabletCounts ? fractionalSingleHint(parseFloat(dosing[med.id].amount), strengths, med) : null}
              <div class="dose-inline">
                {#if dosing[med.id].tabletCounts && strengths.length > 1}
                  <span class="dose-label">Tablets</span>
                  {@render tabletPicker(med.id, dosing[med.id].tabletCounts!, (amt) => { dosing[med.id].amount = amt; })}
                {:else}
                  <span class="dose-label">Amount</span>
                  <input bind:value={dosing[med.id].amount} class="dose-input" />
                  <span class="dose-unit">{med.dose_unit || 'mg'}</span>
                {/if}
                <span class="dose-label" style="margin-left:6px;">at</span>
                <input type="time" bind:value={dosing[med.id].time} class="dose-input wide" />
                <button class="dose-save" onclick={() => saveDose(med.id)}>Log dose</button>
                <button class="dose-cancel" onclick={cancelDose}>Cancel</button>
                {#if hint}
                  <div class="split-hint" style="width:100%;">
                    Counts as {hint} — <button type="button" class="inline-link" onclick={() => openSupplyFor(med.id)}>add another tablet strength in Supply &amp; scripts</button> to combine tablets.
                  </div>
                {/if}
              </div>
            {/if}
            {#if supplyId === med.id}
              <MedSupply {med} supplies={suppliesFor(med.id)} onchange={loadSupplies} onclose={() => supplyId = null} />
            {/if}
            {#if manageScheduleId === med.id}
              <div class="schedule-edit">
                <div class="schedule-header">Quick-add buttons</div>
                {#each slotsFor(med.id) as slot}
                  <div class="schedule-slot-row">
                    <input bind:value={slot.label} placeholder="Label (e.g. Morning)" class="edit-sm wide" />
                    <input bind:value={slot.dose_amount} placeholder="Amount" class="edit-sm" />
                    <input type="time" bind:value={slot.time_of_day} class="edit-sm wide" />
                    <button class="icon-btn danger" onclick={() => deleteSlot(slot.id)} aria-label="Delete button">
                      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
                    </button>
                    <button class="dose-save" onclick={() => updateSlot(slot)}>Save</button>
                  </div>
                {/each}
                <div class="schedule-slot-row new">
                  <input bind:value={newSlot.label} placeholder="New label" class="edit-sm wide" />
                  <input bind:value={newSlot.dose_amount} placeholder="Amount" class="edit-sm" />
                  <input type="time" bind:value={newSlot.time_of_day} class="edit-sm wide" />
                  <button class="dose-save" onclick={() => addSlot(med.id)}>Add</button>
                </div>
                <div class="schedule-actions">
                  <button class="dose-cancel" onclick={() => manageScheduleId = null}>Done</button>
                </div>
              </div>
            {/if}
            {#if planId === med.id}
              <div class="schedule-edit dose-plan">
                <div class="schedule-header">Dose change plan</div>
                <div class="routine-hint">
                  Planned step up / step down / cease. Each shows as a reminder on its date (Medication page and Dashboard) and
                  stays until applied or deleted. Apply updates the usual dose (or ceases the med) and records it in history.
                </div>
                {#if stepsFor(med.id).length === 0}
                  <div class="routine-hint">No planned changes yet — add one below (e.g. “2027-01-15 → 10 mg”).</div>
                {/if}
                {#each stepsFor(med.id) as st (st.id)}
                  <div class="plan-row">
                    <input type="date" bind:value={st.change_date} class="edit-sm wide" aria-label="Change date" />
                    <select bind:value={st.action} class="edit-sm repeat-select" aria-label="Change type">
                      <option value="dose">Set dose</option>
                      <option value="cease">Cease</option>
                    </select>
                    {#if st.action === 'dose'}
                      <input bind:value={st.new_dose} class="edit-sm" inputmode="decimal" placeholder="Dose" aria-label="New dose" />
                      <span class="dose-unit">{med.dose_unit || 'mg'}</span>
                    {/if}
                    <input bind:value={st.note} class="edit-sm wide" placeholder="Note (optional)" aria-label="Note" />
                    <span class="plan-status {st.status}">{stepTimingText(st)}</span>
                    {#if st.status !== 'upcoming'}
                      <button class="dose-save" onclick={() => applyStep(st)} title="Apply this change now">Apply</button>
                    {/if}
                    <button class="dose-cancel" onclick={() => saveStep(st)}>Save</button>
                    <button class="icon-btn danger" onclick={() => removeStep(st)} aria-label="Delete planned change">
                      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
                    </button>
                  </div>
                {/each}
                <div class="plan-row new">
                  <input type="date" bind:value={newStep.change_date} class="edit-sm wide" aria-label="New change date" />
                  <select bind:value={newStep.action} class="edit-sm repeat-select" aria-label="New change type">
                    <option value="dose">Set dose</option>
                    <option value="cease">Cease</option>
                  </select>
                  {#if newStep.action === 'dose'}
                    <input bind:value={newStep.new_dose} class="edit-sm" inputmode="decimal" placeholder="Dose" aria-label="New dose" />
                    <span class="dose-unit">{med.dose_unit || 'mg'}</span>
                  {/if}
                  <input bind:value={newStep.note} class="edit-sm wide" placeholder="Note (optional)" aria-label="Note" />
                  <button class="dose-save" onclick={() => addStep(med.id)}>Add</button>
                </div>
                <div class="schedule-actions">
                  <button class="dose-cancel" onclick={() => planId = null}>Done</button>
                </div>
              </div>
            {/if}
          {/if}
        {/each}
        {/if}
      {/each}
    </div>

    <div class="right-col">
      <div class="note-card">
        <button class="note-toggle" class:open={noteOpen} onclick={() => noteOpen = !noteOpen} aria-expanded={noteOpen}>
          <svg class="tree-chevron" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
          <span class="card-heading">Note</span>
          {#if !noteOpen && noteText.trim()}
            <span class="note-preview">{noteText}</span>
          {:else if !noteOpen}
            <span class="note-hint">Add a note for {formatDate(selectedDate)}</span>
          {/if}
        </button>
        {#if noteOpen}
          <!-- svelte-ignore a11y_autofocus -->
          <textarea
            class="note-input"
            rows="3"
            placeholder="Anything worth noting about today's medication…"
            bind:value={noteText}
            oninput={queueNoteSave}
            onblur={saveNote}
            autofocus={noteText === ''}
          ></textarea>
        {/if}
      </div>

      <div class="doses-card">
        <div class="doses-header">
          <span class="card-heading">Doses</span>
          <span class="doses-date">{formatDate(selectedDate)}</span>
        </div>
        {#if todayDoses.length === 0}
          <p class="empty-doses">No doses logged</p>
        {:else}
          {#each todayDoses as dose}
            {@const breakdown = formatTabletBreakdown(dose.tablet_counts, supplies, getMed(dose.medication_id))}
            <div class="dose-row" style="background:var({medColor(dose.medication_id)}-soft);">
              <span class="dose-time">{dose.time_taken ?? '--:--'}</span>
              <div class="dose-med-name">
                {getMedName(dose.medication_id)}
                <span class="dose-amount">{dose.dose_amount != null ? `${dose.dose_amount} ${getMedUnit(dose.medication_id)}` : ''}</span>
                {#if breakdown}<span class="dose-tablets">({breakdown})</span>{/if}
              </div>
              <button class="dose-delete" onclick={() => deleteDose(dose.medication_id, dose.time_taken)} aria-label="Delete dose">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
              </button>
            </div>
          {/each}
        {/if}
        <div class="doses-footer">{todayDoses.length} dose{todayDoses.length !== 1 ? 's' : ''} logged</div>
      </div>

      <div class="dose-hist-card">
        <div class="dose-hist-header">
          <span class="card-heading">Dose history</span>
        </div>
        {#if doseHistory.length === 0}
          <p class="empty-doses">No doses logged yet</p>
        {:else}
          {#each doseHistory as month}
            <button class="tree-row month" class:open={openMonths[month.key]} onclick={() => toggleOpen(openMonths, month.key)}>
              <svg class="tree-chevron" width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
              <span class="tree-name">{month.label}</span>
              <span class="tree-count">{month.count}</span>
            </button>
            {#if openMonths[month.key]}
              {#each month.weeks as week}
                <button class="tree-row week" class:open={openWeeks[week.weekStart]} onclick={() => toggleOpen(openWeeks, week.weekStart)}>
                  <svg class="tree-chevron" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
                  <span class="tree-name">Week of {formatDate(week.weekStart)}</span>
                  <span class="tree-count">{week.count}</span>
                </button>
                {#if openWeeks[week.weekStart]}
                  {#each week.days as day}
                    <button class="tree-row day" class:open={openDays[day.date]} onclick={() => toggleOpen(openDays, day.date)}>
                      <svg class="tree-chevron" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M9 6l6 6-6 6"/></svg>
                      <span class="tree-name">{formatDateLong(day.date)}</span>
                      <span class="tree-count">{day.doses.length}</span>
                    </button>
                    {#if openDays[day.date]}
                      {#each day.doses as dose}
                        {@const breakdown = formatTabletBreakdown(dose.tablet_counts, supplies, getMed(dose.medication_id))}
                        <div class="tree-dose" style="background:var({medColor(dose.medication_id)}-soft);">
                          <span class="dose-time">{dose.time_taken ?? '--:--'}</span>
                          <span class="tree-dose-name">{getMedName(dose.medication_id)} <span class="dose-amount">{dose.dose_amount != null ? `${dose.dose_amount} ${getMedUnit(dose.medication_id)}` : ''}</span>{#if breakdown} <span class="dose-tablets">({breakdown})</span>{/if}</span>
                        </div>
                      {/each}
                    {/if}
                  {/each}
                {/if}
              {/each}
            {/if}
          {/each}
        {/if}
      </div>
    </div>
  </div>

  <div class="history-card">
    <div class="card-heading" style="margin-bottom:8px;">Medication history</div>
    {#if history.length === 0}
      <p class="empty-text">No history recorded yet.</p>
    {:else}
      {#each history as h}
        <div class="hist-row">
          <div class="hist-badge-col">
            <span class="hist-badge" style={eventMeta[h.event_type]?.style ?? ''}>{eventMeta[h.event_type]?.label ?? h.event_type}</span>
            {#if histEditId === h.id}
              <input type="date" bind:value={histEdit.event_date} class="hist-date-input" />
            {:else}
              <span class="hist-date">{formatDate(h.event_date)}</span>
            {/if}
          </div>
          <div class="hist-info">
            <div class="hist-med">{h.medication_name}{#if h.hide_from_timeline}<span class="hidden-tag">Hidden from timeline</span>{/if}</div>
            {#if histEditId === h.id}
              <input bind:value={histEdit.detail} placeholder="Add a note…" class="hist-note-input" />
              <label class="hide-check"><input type="checkbox" bind:checked={histEdit.hide} /> Hide from timeline</label>
              <div class="hist-actions">
                <button class="dose-save" onclick={() => saveHistEdit(h.id)}>Save</button>
                <button class="dose-cancel" onclick={() => histEditId = null}>Cancel</button>
              </div>
            {:else}
              <div class="hist-note">{h.detail ?? ''}</div>
            {/if}
          </div>
          {#if histEditId !== h.id}
            <div class="hist-row-actions">
              <button class="icon-btn" onclick={() => startHistEdit(h)} aria-label="Edit history">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"/><path d="M16.5 3.5a2.1 2.1 0 0 1 3 3L7 19l-4 1 1-4Z"/></svg>
              </button>
              <button class="icon-btn danger" onclick={() => deleteHist(h.id)} aria-label="Delete history">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
              </button>
            </div>
          {/if}
        </div>
      {/each}
    {/if}
  </div>
{/if}

<style>
  .page-header { display:flex; justify-content:space-between; align-items:flex-start; margin-bottom:22px; gap:16px; flex-wrap:wrap; }
  .page-title { font-family:'Source Serif 4',serif; font-size:30px; font-weight:600; color:var(--tp); letter-spacing:-.01em; }
  .page-subtitle { font-size:13.5px; color:var(--ts); margin-top:3px; }
  .add-med-btn { display:inline-flex;align-items:center;gap:7px;background:var(--accent);color:#fff;border:none;border-radius:999px;padding:10px 16px;font-size:13px;font-weight:700;cursor:pointer; }

  .add-form { background:var(--card);border:1px solid var(--border);border-radius:18px;padding:20px;box-shadow:var(--shadow);margin-bottom:16px;display:flex;flex-direction:column;gap:14px; }
  .card-heading { font-family:'Source Serif 4',serif; font-size:17px; font-weight:600; color:var(--tp); }
  .add-form-grid { display:flex; gap:12px; flex-wrap:wrap; align-items:end; }
  .text-field { display:flex; flex-direction:column; gap:6px; }
  .text-field.grow { flex:1; min-width:160px; }
  .text-field label { font-size:12px; font-weight:700; color:var(--ts); }
  .text-field input { background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:10px 12px; font-size:13.5px; color:var(--tp); }
  .center-input { text-align:center; width:96px; }
  .repeat-field { flex-basis:100%; }
  .repeat-line { display:flex; align-items:center; gap:6px; flex-wrap:wrap; }
  .repeat-line input { background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:10px 12px; font-size:13.5px; color:var(--tp); }
  .repeat-line .repeat-every { width:52px; }
  .repeat-select { background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:10px 8px; font-size:13.5px; color:var(--tp); font-family:inherit; }
  .repeat-word { font-size:12px; font-weight:600; color:var(--ts); }
  .repeat-preview { font-size:11.5px; color:var(--ts); font-weight:600; }
  .seg-field { display:flex; flex-direction:column; gap:6px; }
  .seg-control { display:flex; background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:3px; gap:2px; }
  .seg-control.sm { padding:2px; }
  .seg-btn { background:transparent; border:none; border-radius:9px; padding:8px 12px; font-size:12.5px; font-weight:700; cursor:pointer; color:var(--ts); font-family:inherit; }
  .seg-btn.active { background:var(--accent); color:#fff; }
  .save-med-btn { background:var(--accent);color:#fff;border:none;border-radius:999px;padding:11px 18px;font-size:13px;font-weight:700;cursor:pointer; }
  .cancel-med-btn { background:var(--inset);color:var(--ts);border:1px solid var(--border);border-radius:999px;padding:11px 18px;font-size:13px;font-weight:700;cursor:pointer; }
  .cancel-med-btn:hover { background:var(--border); }

  .loading-text { color:var(--ts); text-align:center; padding:32px; }
  .empty-text { color:var(--ts); font-size:13px; padding:16px 0; }

  .med-layout { display:grid; grid-template-columns:1.7fr 1fr; gap:16px; align-items:start; }
  .med-list-card { background:var(--card); border:1px solid var(--border); border-radius:18px; box-shadow:var(--shadow); overflow:hidden; }
  .section-divider { font-size:10.5px; letter-spacing:.07em; text-transform:uppercase; font-weight:800; color:var(--tm); border-top:1px solid var(--border); padding:10px 18px 6px; }
  .section-divider:first-child { border-top:none; }
  .section-empty { font-size:12.5px; color:var(--tm); padding:4px 18px 12px; }

  .med-row { display:flex; align-items:center; gap:10px; padding:9px 18px; border-top:1px solid var(--border); }
  .med-row.menu-open { position: relative; z-index: 51; }
  .med-row.dimmed { opacity:.6; }
  .med-row.dimmed.menu-open { opacity: 1; }
  .med-row.due-today { background: var(--amber-soft); }
  .med-row.overdue { background: var(--red-soft); }
  .due-badge { font-size:10.5px; font-weight:700; padding:3px 9px; border-radius:999px; border:none; white-space:nowrap; font-family:inherit; font-variant-numeric:tabular-nums; }
  .due-badge.upcoming { background:var(--inset); color:var(--ts); }
  .due-badge.due { background:var(--amber-soft); color:var(--amber-fg); }
  .due-badge.overdue { background:var(--red-soft); color:var(--red-fg); }
  button.due-badge { cursor:pointer; }
  .med-row.due-today .due-badge.due, .med-row.overdue .due-badge.overdue { background:var(--card); }
  .med-info { flex:1; min-width:0; display:flex; flex-direction:row; align-items:baseline; gap:9px; flex-wrap:wrap; }
  .med-name { font-size:13.5px; font-weight:600; color:var(--tp); display:inline-block; padding:3px 9px; border-radius:7px; }
  .med-detail { font-size:11.5px; color:var(--tm); }
  .med-row.two-line { flex-direction:column; align-items:stretch; gap:7px; padding:10px 18px; }
  .med-line { display:flex; align-items:center; gap:10px; min-width:0; }
  .med-line.second { flex-wrap:wrap; }
  .med-line.second .dose-buttons { justify-content:flex-start; flex:1; }
  .supply-badges { display:flex; gap:6px; flex-wrap:wrap; justify-content:flex-end; margin-left:auto; }
  .supply-badge { font-size:10.5px; font-weight:700; padding:3px 9px; border-radius:999px; border:none; cursor:pointer; white-space:nowrap; font-variant-numeric:tabular-nums; background:var(--accent-soft); color:var(--accent-fg); }
  .supply-badge.low { background:var(--amber-soft); color:var(--amber-fg); }
  .supply-badge.out { background:var(--red-soft); color:var(--red-fg); }
  .ceased-badge { font-size:10.5px; font-weight:700; color:var(--red-fg); background:var(--red-soft); padding:3px 9px; border-radius:999px; }

  .dose-buttons { display:flex; gap:6px; flex-wrap:wrap; justify-content:flex-end; align-items:center; flex-shrink:1; min-width:0; }

  /* 3-dot per-row actions menu */
  .med-menu { position:relative; flex-shrink:0; }
  .menu-trigger { width:30px; }
  .menu-backdrop { position:fixed; inset:0; z-index:40; background:transparent; border:none; cursor:default; padding:0; }
  .menu-pop { position:fixed; z-index:50; min-width:148px; background:var(--card); border:1px solid var(--border); border-radius:12px; box-shadow:0 8px 24px rgba(0,0,0,.14); padding:5px; display:flex; flex-direction:column; gap:1px; }
  .menu-item { display:flex; align-items:center; gap:10px; width:100%; background:transparent; border:none; border-radius:8px; padding:9px 11px; font-size:13px; font-weight:600; color:var(--tp); cursor:pointer; font-family:inherit; text-align:left; }
  .menu-item:hover { background:var(--inset); }
  .menu-item.danger { color:var(--red-fg); }
  .slot-btn { background:var(--accent-soft); color:var(--accent-fg); border:1px solid var(--border); border-radius:999px; padding:6px 11px; font-size:11.5px; font-weight:700; cursor:pointer; white-space:nowrap; }
  .add-dose-btn { display:inline-flex;align-items:center;justify-content:center;width:28px;height:28px;background:var(--card);color:var(--accent-fg);border:2px solid var(--accent-fg);border-radius:999px;padding:0;cursor:pointer;flex-shrink:0; }
  .add-dose-btn:hover { background:var(--accent-soft); }
  .icon-btn { width:28px;height:28px;border-radius:8px;border:1px solid var(--border);background:var(--card);color:var(--ts);display:flex;align-items:center;justify-content:center;cursor:pointer;flex-shrink:0; }
  .icon-btn.danger { color:var(--red-fg); }
  .icon-btn:hover { background:var(--inset); }

  .med-edit { display:flex; align-items:center; gap:8px; padding:12px 18px; border-top:1px solid var(--border); background:var(--inset); flex-wrap:wrap; }
  .repeat-edit-row { display:flex; align-items:center; gap:6px; flex-wrap:wrap; width:100%; padding-top:8px; border-top:1px dashed var(--border); }
  .edit-name { flex:1; min-width:120px; background:var(--card); border:1px solid var(--border); border-radius:9px; padding:8px; font-size:13px; color:var(--tp); }
  .edit-sm { width:70px; background:var(--card); border:1px solid var(--border); border-radius:9px; padding:8px; font-size:12.5px; color:var(--tp); text-align:center; }
  .edit-sm.repeat-select { width:auto; min-width:88px; padding:8px 6px; font-family:inherit; }

  .dose-inline { display:flex;align-items:center;gap:9px;padding:12px 18px;background:var(--inset);border-top:1px solid var(--border);flex-wrap:wrap; }
  .dose-label { font-size:11.5px; color:var(--ts); font-weight:600; }
  .dose-input { width:64px;background:var(--card);border:1px solid var(--border);border-radius:9px;padding:7px;font-size:12.5px;color:var(--tp);text-align:center;font-variant-numeric:tabular-nums; }
  .dose-input.wide { width:96px; }
  .dose-unit { font-size:12px; color:var(--tm); }
  .dose-save { background:var(--accent);color:#fff;border:none;border-radius:999px;padding:8px 15px;font-size:12px;font-weight:700;cursor:pointer; }
  .dose-cancel { background:transparent;border:none;color:var(--ts);font-size:12px;font-weight:600;cursor:pointer; }
  .bulk-dose-item { width:100%; display:flex; flex-direction:column; gap:4px; }
  .tablet-picker { display:inline-flex; align-items:center; gap:6px; flex-wrap:wrap; }
  .tab-stepper { display:inline-flex; align-items:center; gap:3px; background:var(--card); border:1px solid var(--border); border-radius:9px; padding:2px 7px 2px 3px; }
  .tab-step { width:22px; height:22px; border:none; border-radius:6px; background:var(--inset); color:var(--tp); font-size:13px; font-weight:700; cursor:pointer; display:inline-flex; align-items:center; justify-content:center; padding:0; }
  .tab-step:hover { background:var(--accent-soft); color:var(--accent-fg); }
  .tab-count { width:34px; border:none; background:transparent; color:var(--tp); font-size:12.5px; font-weight:700; text-align:center; font-variant-numeric:tabular-nums; padding:2px 0; }
  .tab-count:focus { outline:none; }
  .tab-str { font-size:11.5px; color:var(--ts); font-weight:600; white-space:nowrap; margin-left:2px; }
  .tab-plus { font-size:12px; font-weight:700; color:var(--tm); }
  .tab-eq { font-size:12px; color:var(--ts); font-variant-numeric:tabular-nums; white-space:nowrap; margin-left:2px; }
  .tab-eq strong { color:var(--tp); }
  .routine-hint { font-size:11.5px; color:var(--tm); line-height:1.45; }
  .split-hint { font-size:11.5px; color:var(--amber-fg); padding-left:26px; line-height:1.45; }
  .inline-link { background:none; border:none; padding:0; color:var(--accent-fg); font-size:inherit; font-weight:700; text-decoration:underline; cursor:pointer; font-family:inherit; }
  .dose-tablets { font-size:11px; color:var(--ts); font-variant-numeric:tabular-nums; }

  .schedule-edit { display:flex; flex-direction:column; gap:10px; padding:12px 18px; border-top:1px solid var(--border); background:var(--inset); }
  .schedule-header { font-size:12px; font-weight:700; color:var(--ts); text-transform:uppercase; letter-spacing:0.05em; }
  .schedule-slot-row { display:flex; align-items:center; gap:8px; flex-wrap:wrap; }
  .schedule-slot-row.new { margin-top:4px; padding-top:10px; border-top:1px dashed var(--border); }
  .plan-row { display:flex; align-items:center; gap:6px; flex-wrap:wrap; }
  .plan-row.new { margin-top:4px; padding-top:10px; border-top:1px dashed var(--border); }
  .plan-status { font-size:11px; font-weight:700; color:var(--tm); white-space:nowrap; }
  .plan-status.due { color:var(--amber-fg); }
  .plan-status.overdue { color:var(--red-fg); }
  .edit-sm.wide { flex:1; min-width:140px; }
  .schedule-actions { display:flex; justify-content:flex-end; margin-top:4px; }

  .right-col { display:flex; flex-direction:column; gap:16px; }
  .note-card { background:var(--card); border:1px solid var(--border); border-radius:18px; box-shadow:var(--shadow); overflow:hidden; }
  .note-toggle { display:flex; align-items:center; gap:9px; width:100%; padding:14px 18px; background:transparent; border:none; cursor:pointer; text-align:left; font-family:inherit; }
  .note-toggle:hover { background:var(--inset); }
  .note-toggle.open > .tree-chevron { transform:rotate(90deg); }
  .note-preview { flex:1; min-width:0; font-size:12.5px; color:var(--ts); white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
  .note-hint { flex:1; min-width:0; font-size:12px; color:var(--tm); text-align:right; }
  .note-input { display:block; width:calc(100% - 36px); margin:0 18px 16px; min-height:74px; resize:vertical; background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:10px 12px; font-size:13px; line-height:1.5; color:var(--tp); }
  .doses-card { background:var(--card); border:1px solid var(--border); border-radius:18px; box-shadow:var(--shadow); overflow:hidden; }
  .doses-header { display:flex; justify-content:space-between; align-items:center; padding:16px 18px 12px; }
  .doses-date { font-size:11.5px; color:var(--tm); }
  .empty-doses { color:var(--ts); text-align:center; padding:24px; font-size:13px; }
  .dose-row { display:flex; align-items:center; gap:11px; padding:11px 18px; border-top:1px solid var(--border); }
  .dose-time { font-size:12px; color:var(--ts); font-variant-numeric:tabular-nums; width:42px; font-weight:600; }
  .dose-med-name { flex:1; min-width:0; font-size:13px; color:var(--tp); }
  .dose-amount { color:var(--tm); font-size:12px; }
  .dose-delete { width:24px;height:24px;border-radius:50%;border:none;background:transparent;color:var(--tm);display:flex;align-items:center;justify-content:center;cursor:pointer; }
  .doses-footer { padding:12px 18px; border-top:1px solid var(--border); font-size:12px; color:var(--tm); }

  .dose-hist-card { background:var(--card); border:1px solid var(--border); border-radius:18px; box-shadow:var(--shadow); overflow:hidden; }
  .dose-hist-header { padding:16px 18px 12px; }
  .tree-row { display:flex; align-items:center; gap:8px; width:100%; background:transparent; border:none; border-top:1px solid var(--border); cursor:pointer; font-family:inherit; text-align:left; color:var(--tp); }
  .tree-row:hover { background:var(--inset); }
  .tree-chevron { flex-shrink:0; transition:transform .15s; color:var(--tm); }
  .tree-row.open > .tree-chevron { transform:rotate(90deg); }
  .tree-name { flex:1; min-width:0; white-space:nowrap; overflow:hidden; text-overflow:ellipsis; }
  .tree-count { font-size:11px; font-weight:700; color:var(--tm); background:var(--inset); border-radius:999px; padding:2px 8px; font-variant-numeric:tabular-nums; flex-shrink:0; }
  .tree-row.month { padding:12px 18px; font-size:13px; font-weight:700; }
  .tree-row.week { padding:10px 18px 10px 30px; font-size:12px; font-weight:600; color:var(--ts); }
  .tree-row.day { padding:9px 18px 9px 44px; font-size:12px; color:var(--ts); }
  .tree-row.week .tree-count, .tree-row.day .tree-count { background:transparent; }
  .tree-dose { display:flex; align-items:center; gap:11px; padding:9px 18px 9px 44px; border-top:1px solid var(--border); }
  .tree-dose-name { flex:1; min-width:0; font-size:12.5px; color:var(--tp); }

  .history-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:22px; box-shadow:var(--shadow); margin-top:16px; display:flex; flex-direction:column; gap:4px; }
  .hidden-tag { font-size:10.5px; font-weight:700; color:var(--tm); background:var(--inset); border-radius:6px; padding:2px 7px; margin-left:8px; vertical-align:1px; }
  .hide-check { display:inline-flex; align-items:center; gap:6px; font-size:12px; font-weight:600; color:var(--ts); cursor:pointer; }
  .hide-check input { accent-color:var(--accent); margin:0; }
  .hist-row { display:flex; gap:14px; padding:12px 0; border-top:1px solid var(--border); align-items:flex-start; }
  .hist-badge-col { width:104px; flex-shrink:0; display:flex; flex-direction:column; gap:5px; }
  .hist-badge { font-size:10.5px; font-weight:700; padding:3px 9px; border-radius:999px; text-align:center; }
  .hist-date { font-size:11.5px; color:var(--tm); font-variant-numeric:tabular-nums; text-align:center; }
  .hist-date-input { font-size:11.5px; border:1px solid var(--border); border-radius:8px; padding:5px; background:var(--inset); color:var(--tp); }
  .hist-info { flex:1; min-width:0; display:flex; flex-direction:column; gap:6px; }
  .hist-med { font-size:13.5px; font-weight:600; color:var(--tp); }
  .hist-note { font-size:12.5px; color:var(--ts); }
  .hist-note-input { width:100%; font-size:12.5px; border:1px solid var(--border); border-radius:9px; padding:8px 10px; background:var(--inset); color:var(--tp); }
  .hist-actions { display:flex; gap:8px; }
  .hist-row-actions { display:flex; gap:6px; flex-shrink:0; }
  .header-actions { display:flex; align-items:center; gap:10px; flex-wrap:wrap; }
  .day-nav { display:flex; align-items:center; gap:2px; background:var(--card); border:1px solid var(--border); border-radius:999px; padding:4px; box-shadow:var(--shadow); }
  .day-arrow { width:30px;height:30px;border-radius:50%;border:none;background:transparent;color:var(--ts);display:flex;align-items:center;justify-content:center;cursor:pointer; }
  .day-arrow:disabled { color:var(--tm); cursor:not-allowed; }
  .day-label { font-weight:700; font-size:13px; padding:0 6px; min-width:108px; text-align:center; letter-spacing:.01em; }
  .today-btn { background:var(--accent-soft);color:var(--accent-fg);border:none;border-radius:999px;padding:6px 12px;font-size:12px;font-weight:700;cursor:pointer;margin-left:4px; }
  .today-btn:hover { background:var(--accent); color:#fff; }
</style>
