<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount, onDestroy, tick } from 'svelte';
  import { page } from '$app/stores';
  import { formatDateLong, todayISO, shiftISO, weekdayIndex } from '$lib/formatDate';
  import DayPicker from '$lib/components/DayPicker.svelte';
  import { dateFromUrl, pushDate } from '$lib/dateParam';
  import { computeDayLoad, areaScores, dominantArea, LOAD_AREAS, AREA_KEYS, type LoadMix } from '$lib/load';
  import { isImageFile, prepareImage } from '$lib/images';
  import { showToast } from '$lib/stores/toast.svelte';
  import { confirmAction } from '$lib/stores/confirm.svelte';
  import AttachmentViewer from '$lib/components/AttachmentViewer.svelte';

  let today = $state(todayISO());
  let selectedDate = $state(dateFromUrl($page.url));
  let categories = $state<any[]>([]);
  let activityTypes = $state<any[]>([]);
  let entries = $state<any[]>([]);
  let loading = $state(true);

  // 30-minute slots (0..47 = 00:00..23:30). Daytime 6:00 AM – 11:00 PM is always
  // visible; overnight 11:00 PM – 6:00 AM lives in a collapsed-by-default section.
  const DAY_SLOTS = Array.from({ length: 34 }, (_, i) => i + 12); // 12 (6:00 AM) .. 45 (10:30 PM)
  const NIGHT_SLOTS = [46, 47, ...Array.from({ length: 12 }, (_, i) => i)]; // 11:00 PM, 11:30 PM, 12:00 AM .. 5:30 AM
  const FATIGUE_OPTION = '__fatigue__';
  let slotMap = $state<Record<number, number>>({});
  // Optional per-slot override; absent means use the activity type's default.
  let appliedMap = $state<Record<number, number>>({});
  let exertionMap = $state<Record<number, number>>({});
  // Optional second activity in the same slot; load takes the higher score per area.
  let secondaryMap = $state<Record<number, number>>({});
  // Explicit per-slot load scores (0-5); absent areas follow the category/secondary scores.
  let scoreMap = $state<Record<number, Partial<LoadMix>>>({});
  // Slot whose load-mix panel is open, and the slot whose secondary-activity picker is open.
  let mixOpen = $state<number | null>(null);
  let secondPick = $state<number | null>(null);
  // Inserted Fatigue Rating rows anchored to a slot_index (does not take up a timeslot).
  let fatigueMap = $state<Record<number, string>>({});
  let showOvernight = $state(false);
  let saveChain: Promise<void> = Promise.resolve();

  // ── Excel export panel ──
  let showExport = $state(false);
  let exportFrom = $state(shiftISO(dateFromUrl($page.url), -6));
  let exportTo = $state(dateFromUrl($page.url));
  let exportingXlsx = $state(false);

  function setExportPreset(days: number | 'week') {
    if (days === 'week') {
      const mondayOffset = (weekdayIndex(selectedDate) + 6) % 7;
      exportFrom = shiftISO(selectedDate, -mondayOffset);
      const sunday = shiftISO(exportFrom, 6);
      exportTo = sunday > today ? today : sunday;
    } else {
      exportTo = selectedDate;
      exportFrom = shiftISO(selectedDate, -(days - 1));
    }
  }

  async function runExportXlsx() {
    if (!exportFrom || !exportTo || exportingXlsx) return;
    exportingXlsx = true;
    try {
      const path = await invoke<string>('export_activity_xlsx', {
        fromDate: exportFrom,
        toDate: exportTo,
      });
      showToast(`Exported to ${path}`);
      showExport = false;
    } catch (e) {
      showToast(`Export failed: ${e}`, 'error');
    } finally {
      exportingXlsx = false;
    }
  }

  function slotLabel(index: number): string {
    const h24 = Math.floor(index / 2);
    const mins = index % 2 === 0 ? '00' : '30';
    const ampm = h24 < 12 ? 'AM' : 'PM';
    const h12 = h24 % 12 || 12;
    return `${h12}:${mins} ${ampm}`;
  }

  function areaColor(area: string | null | undefined): string {
    return LOAD_AREAS.find((a) => a.key === area)?.color ?? 'transparent';
  }

  function legacyExertion(cost: unknown): number {
    const value = String(cost ?? 'Medium').toLowerCase();
    if (value === 'low') return 2;
    if (value === 'high') return 5;
    return 3;
  }

  function isNoExertionType(actType: any | undefined): boolean {
    if (!actType) return false;
    return String(actType.name ?? '').trim().toLowerCase() === 'sleep' || Number(actType.default_exertion) === 0;
  }

  function effectiveTypeExertion(actType: any | undefined): number {
    if (isNoExertionType(actType)) return 0;
    const value = Number(actType?.default_exertion ?? legacyExertion(actType?.default_energy_cost));
    return Number.isFinite(value) ? Math.min(5, Math.max(1, Math.round(value))) : 3;
  }

  function slotExertion(slotIdx: number): number | null {
    return exertionMap[slotIdx] ?? null;
  }

  function slotEffectiveExertion(slotIdx: number): number | null {
    const typeId = slotMap[slotIdx];
    if (typeId == null) return null;
    const actType = getType(typeId);
    if (isNoExertionType(actType)) return 0;
    return slotExertion(slotIdx) ?? appliedMap[slotIdx] ?? effectiveTypeExertion(actType);
  }

  function slotScores(slotIdx: number): LoadMix {
    const typeId = slotMap[slotIdx];
    const actType = typeId != null ? getType(typeId) : undefined;
    const secType = secondaryMap[slotIdx] != null ? getType(secondaryMap[slotIdx]) : undefined;
    return areaScores(actType, secType, categories, scoreMap[slotIdx] ?? null);
  }

  function slotAreaColor(slotIdx: number): string {
    return areaColor(dominantArea(slotScores(slotIdx)));
  }

  function entryOverrides(entry: any): Partial<LoadMix> {
    const o: Partial<LoadMix> = {};
    for (const key of AREA_KEYS) {
      const v = entry[`${key}_score`];
      if (v != null) o[key] = Number(v);
    }
    return o;
  }

  function entryMix(entry: any): LoadMix {
    const t = getType(entry.activity_type_id);
    const sec = entry.secondary_type_id != null ? getType(entry.secondary_type_id) : undefined;
    return areaScores(t, sec, categories, entryOverrides(entry));
  }

  function energyTier(actType: any | undefined, cat: any | undefined, applied: number | null): '' | 'tier-low' | 'tier-medium' | 'tier-high' | 'tier-sleep' {
    if (!actType) return '';
    if (cat?.name?.toLowerCase().includes('sleep') || isNoExertionType(actType)) return 'tier-sleep';
    const exertion = applied ?? effectiveTypeExertion(actType);
    if (exertion <= 2) return 'tier-low';
    if (exertion >= 4) return 'tier-high';
    return 'tier-medium';
  }

  function fmtHours(h: number): string {
    return Number.isInteger(h) ? String(h) : h.toFixed(1);
  }

  // ── Manage panel ──
  // Categories and activity types were seed-only until now; this panel is the only place
  // they can be created, retuned or removed. Collapsed by default so it stays out of the
  // way of daily entry.
  let showManage = $state(false);
  let typeUsage = $state<any[]>([]);
  let manageError = $state('');
  const EXERTIONS = [
    { value: 1, label: '1 · Very light' },
    { value: 2, label: '2 · Light' },
    { value: 3, label: '3 · Moderate' },
    { value: 4, label: '4 · Hard' },
    { value: 5, label: '5 · Very hard' },
  ];
  const MANAGE_EXERTIONS = [
    { value: 0, label: '0 · No load' },
    ...EXERTIONS,
  ];

  let newCatName = $state('');
  let newCatPhys = $state(0);
  let newCatSoc = $state(0);
  let newCatCog = $state(0);
  let newCatSen = $state(0);
  let newTypeName = $state('');
  let newTypeCatId = $state<number | null>(null);
  let newTypeExertion = $state(3);

  onMount(async () => {
    try {
      const [cats, types, usage] = await Promise.all([
        invoke<any[]>('list_activity_categories'),
        invoke<any[]>('list_activity_types', { categoryId: null }),
        invoke<any[]>('list_activity_types_with_usage'),
      ]);
      categories = cats;
      activityTypes = types;
      typeUsage = usage;
      await Promise.all([loadDayActivities(), loadExposures(), loadNotes()]);
    } catch (e) {
      console.error('Error loading activity data:', e);
    } finally {
      loading = false;
    }
  });

  async function loadDayActivities() {
    const date = selectedDate;
    const [dayEntries, daySlots, dayFatigues] = await Promise.all([
      invoke<any[]>('get_activities_for_date', { date }),
      invoke<{ log_date: string; slot_index: number; activity_type_id: number; exertion?: number | null; applied_exertion?: number | null; secondary_type_id?: number | null; physical_score?: number | null; social_score?: number | null; cognitive_score?: number | null; sensory_score?: number | null }[]>('get_activity_slots_for_date', { date }),
      invoke<{ log_date: string; slot_index: number; rating: number }[]>('get_activity_fatigue_for_date', { date }),
    ]);
    if (date !== selectedDate) return;
    entries = dayEntries;
    const map: Record<number, number> = {};
    for (const s of daySlots) map[s.slot_index] = s.activity_type_id;
    slotMap = map;
    const eMap: Record<number, number> = {};
    for (const slot of daySlots) {
      const value = Number(slot.exertion);
      if (Number.isInteger(value) && value >= 1 && value <= 5) eMap[slot.slot_index] = value;
    }
    exertionMap = eMap;
    appliedMap = Object.fromEntries(daySlots.filter(s => s.applied_exertion != null).map(s => [s.slot_index, s.applied_exertion!]));
    const secMap: Record<number, number> = {};
    const ovMap: Record<number, Partial<LoadMix>> = {};
    for (const s of daySlots) {
      if (s.secondary_type_id != null) secMap[s.slot_index] = s.secondary_type_id;
      const o: Partial<LoadMix> = {};
      for (const key of AREA_KEYS) {
        const v = s[`${key}_score`];
        if (v != null) o[key] = Number(v);
      }
      if (Object.keys(o).length) ovMap[s.slot_index] = o;
    }
    secondaryMap = secMap;
    scoreMap = ovMap;
    const fMap: Record<number, string> = {};
    for (const f of dayFatigues) fMap[f.slot_index] = f.rating.toFixed(1);
    fatigueMap = fMap;
  }

  function getType(typeId: number): any | undefined {
    return activityTypes.find((t: any) => t.id === typeId);
  }
  function getCategory(catId: number | null | undefined): any | undefined {
    return categories.find((c: any) => c.id === catId);
  }

  let filledCount = $derived(Object.keys(slotMap).length);
  let overnightFilledCount = $derived(
    NIGHT_SLOTS.filter((i) => slotMap[i] != null || fatigueMap[i] !== undefined).length
  );
  let totalEntryHours = $derived(entries.reduce((sum, e) => sum + (Number(e.duration_hours) || 0), 0));
  let isLegacyDay = $derived(filledCount === 0 && entries.length > 0);

  function commitSlot(
    slotIndex: number,
    activityTypeId: number | null,
    exertion: number | null = null,
    secondaryTypeId: number | null = null,
    overrides: Partial<LoadMix> | null = null,
  ) {
    const date = selectedDate;
    const prevType = slotMap[slotIndex] ?? null;
    const sendSecondary = activityTypeId != null && secondaryTypeId != null && secondaryTypeId !== activityTypeId ? secondaryTypeId : null;
    const next = { ...slotMap };
    const nextExertions = { ...exertionMap };
    const nextApplied = { ...appliedMap };
    const nextSecondary = { ...secondaryMap };
    const nextScores = { ...scoreMap };
    if (activityTypeId == null) {
      delete next[slotIndex];
      delete nextExertions[slotIndex];
      delete nextApplied[slotIndex];
      delete nextSecondary[slotIndex];
      delete nextScores[slotIndex];
    } else {
      next[slotIndex] = activityTypeId;
      if (exertion == null) delete nextExertions[slotIndex];
      else nextExertions[slotIndex] = exertion;
      nextApplied[slotIndex] = exertion ?? effectiveTypeExertion(getType(activityTypeId));
      if (sendSecondary == null) delete nextSecondary[slotIndex];
      else nextSecondary[slotIndex] = sendSecondary;
      if (overrides && Object.keys(overrides).length) nextScores[slotIndex] = { ...overrides };
      else delete nextScores[slotIndex];
    }
    slotMap = next;
    exertionMap = nextExertions;
    appliedMap = nextApplied;
    secondaryMap = nextSecondary;
    scoreMap = nextScores;
    if (activityTypeId == null) {
      if (mixOpen === slotIndex) mixOpen = null;
    }
    if (secondPick === slotIndex && (activityTypeId == null || prevType !== activityTypeId || sendSecondary != null)) {
      secondPick = null;
    }

    const ov = activityTypeId != null ? (overrides ?? {}) : {};
    saveChain = saveChain.then(async () => {
      try {
        const updated = await invoke<any[]>('set_activity_slot', {
          logDate: date,
          slotIndex,
          activityTypeId,
          exertion,
          secondaryTypeId: sendSecondary,
          physicalScore: ov.physical ?? null,
          socialScore: ov.social ?? null,
          cognitiveScore: ov.cognitive ?? null,
          sensoryScore: ov.sensory ?? null,
        });
        if (date === selectedDate) entries = updated;
      } catch (e) {
        showToast(`Couldn't save slot: ${e}`, 'error');
        if (date === selectedDate) await loadDayActivities();
      }
    });
  }

  function setSlotExertion(slotIndex: number, value: string) {
    const typeId = slotMap[slotIndex];
    if (typeId == null) return;
    commitSlot(
      slotIndex,
      typeId,
      value === '' ? null : Number(value),
      secondaryMap[slotIndex] ?? null,
      scoreMap[slotIndex] ?? null,
    );
  }

  function setSlotSecondary(slotIndex: number, value: string) {
    const typeId = slotMap[slotIndex];
    if (typeId == null) return;
    const sid = value === '' || value === FATIGUE_OPTION ? null : Number(value);
    commitSlot(slotIndex, typeId, slotExertion(slotIndex), sid, scoreMap[slotIndex] ?? null);
  }

  function openSecondPicker(slotIndex: number) {
    secondPick = slotIndex;
    tick().then(() => {
      const el = document.getElementById(`slot-second-${slotIndex}`) as HTMLSelectElement | null;
      el?.focus();
    });
  }

  function setMixScore(slotIndex: number, area: string, value: string) {
    const typeId = slotMap[slotIndex];
    if (typeId == null) return;
    const next: Partial<LoadMix> = { ...(scoreMap[slotIndex] ?? {}) };
    if (value === '') delete (next as Record<string, number>)[area];
    else (next as Record<string, number>)[area] = Math.min(5, Math.max(0, Math.round(Number(value))));
    commitSlot(slotIndex, typeId, slotExertion(slotIndex), secondaryMap[slotIndex] ?? null, next);
  }

  function resetMix(slotIndex: number) {
    const typeId = slotMap[slotIndex];
    if (typeId == null) return;
    commitSlot(slotIndex, typeId, slotExertion(slotIndex), secondaryMap[slotIndex] ?? null, null);
  }

  // Pending debounced fatigue saves, keyed by `${date}|${slotIdx}`, so typing saves
  // automatically and can be flushed before navigating away or switching days.
  const fatigueTimers = new Map<string, { timer: ReturnType<typeof setTimeout>; flush: () => void }>();

  function cancelFatigueTimer(date: string, slotIdx: number) {
    const key = `${date}|${slotIdx}`;
    const pending = fatigueTimers.get(key);
    if (pending) {
      clearTimeout(pending.timer);
      fatigueTimers.delete(key);
    }
  }

  function flushPendingFatigueSaves() {
    const pending = [...fatigueTimers.values()];
    fatigueTimers.clear();
    for (const p of pending) {
      clearTimeout(p.timer);
      p.flush();
    }
  }

  onDestroy(flushPendingFatigueSaves);

  function handleSlotChange(slotIdx: number, e: Event & { currentTarget: HTMLSelectElement }) {
    const val = e.currentTarget.value;
    if (val === FATIGUE_OPTION) {
      // Keep the timeslot's existing activity intact and insert a Fatigue Rating row right below it.
      e.currentTarget.value = slotMap[slotIdx] != null ? String(slotMap[slotIdx]) : '';
      if (fatigueMap[slotIdx] === undefined) {
        fatigueMap = { ...fatigueMap, [slotIdx]: '' };
      }
      tick().then(() => {
        const input = document.getElementById(`fatigue-input-${slotIdx}`) as HTMLInputElement | null;
        input?.focus();
        input?.select();
      });
      return;
    }
    commitSlot(slotIdx, val ? Number(val) : null);
  }

  function queueFatigueDbWrite(date: string, slotIdx: number, rating: number | null) {
    saveChain = saveChain.then(async () => {
      try {
        await invoke('set_activity_fatigue_rating', {
          logDate: date,
          slotIndex: slotIdx,
          rating,
        });
      } catch (e) {
        showToast(`Couldn't save fatigue rating: ${e}`, 'error');
        if (date === selectedDate) await loadDayActivities();
      }
    });
  }

  function onFatigueInput(slotIdx: number, value: string) {
    const date = selectedDate;
    fatigueMap = { ...fatigueMap, [slotIdx]: value };
    cancelFatigueTimer(date, slotIdx);
    const trimmed = String(value ?? '').trim();
    if (trimmed === '') return;
    const parsed = parseFloat(trimmed);
    if (!Number.isFinite(parsed) || parsed < 0 || parsed > 10) return;
    const rounded = Math.round(parsed * 10) / 10;
    const key = `${date}|${slotIdx}`;
    const flush = () => queueFatigueDbWrite(date, slotIdx, rounded);
    const timer = setTimeout(() => {
      fatigueTimers.delete(key);
      flush();
    }, 250);
    fatigueTimers.set(key, { timer, flush });
  }

  function saveFatigue(slotIdx: number, value?: string) {
    const date = selectedDate;
    cancelFatigueTimer(date, slotIdx);
    const raw = String(value ?? fatigueMap[slotIdx] ?? '').trim();
    if (raw === '') {
      // Clear from DB if previously saved, but keep the row open until dismissed with ×.
      queueFatigueDbWrite(date, slotIdx, null);
      return;
    }
    const parsed = parseFloat(raw);
    if (!Number.isFinite(parsed) || parsed < 0 || parsed > 10) {
      showToast('Enter a fatigue rating between 0.0 and 10.0', 'error');
      return;
    }
    const rounded = Math.round(parsed * 10) / 10;
    fatigueMap = { ...fatigueMap, [slotIdx]: rounded.toFixed(1) };
    queueFatigueDbWrite(date, slotIdx, rounded);
  }

  function removeFatigue(slotIdx: number) {
    const date = selectedDate;
    cancelFatigueTimer(date, slotIdx);
    const next = { ...fatigueMap };
    delete next[slotIdx];
    fatigueMap = next;
    queueFatigueDbWrite(date, slotIdx, null);
  }

  // ── Manage: categories & activity types ──
  // Every write re-reads the lists so the day's rows, the load bars and the manage panel
  // can't drift apart, and surfaces the backend's message (duplicate name, still-in-use)
  // rather than failing silently.
  async function reloadDefinitions() {
    const [cats, types, usage] = await Promise.all([
      invoke<any[]>('list_activity_categories'),
      invoke<any[]>('list_activity_types', { categoryId: null }),
      invoke<any[]>('list_activity_types_with_usage'),
    ]);
    categories = cats;
    activityTypes = types;
    typeUsage = usage;
  }

  async function run(fn: () => Promise<unknown>) {
    manageError = '';
    try {
      await fn();
      await reloadDefinitions();
    } catch (e) {
      manageError = String(e);
    }
  }

  function saveCategory(cat: any) {
    return run(() => invoke('update_activity_category', {
      id: cat.id,
      name: cat.name,
      physicalScore: Math.round(Number(cat.physical_score) || 0),
      socialScore: Math.round(Number(cat.social_score) || 0),
      cognitiveScore: Math.round(Number(cat.cognitive_score) || 0),
      sensoryScore: Math.round(Number(cat.sensory_score) || 0),
    }));
  }

  function addCategory() {
    return run(async () => {
      await invoke('create_activity_category', {
        name: newCatName,
        physicalScore: newCatPhys,
        socialScore: newCatSoc,
        cognitiveScore: newCatCog,
        sensoryScore: newCatSen,
      });
      newCatName = '';
      newCatPhys = 0;
      newCatSoc = 0;
      newCatCog = 0;
      newCatSen = 0;
    });
  }

  function removeCategory(id: number) {
    return run(() => invoke('delete_activity_category', { id }));
  }

  function saveType(t: any) {
    return run(() => invoke('update_activity_type', {
      id: t.id,
      name: t.name,
      categoryId: Number(t.category_id),
      defaultExertion: Number(t.default_exertion ?? legacyExertion(t.default_energy_cost)),
    }));
  }

  function addType() {
    return run(async () => {
      await invoke('create_activity_type', {
        name: newTypeName,
        categoryId: Number(newTypeCatId),
        defaultExertion: Number(newTypeExertion),
      });
      newTypeName = '';
      newTypeCatId = null;
      newTypeExertion = 3;
    });
  }

  function removeType(id: number) {
    return run(() => invoke('delete_activity_type', { id }));
  }

  function setArchived(id: number, archived: boolean) {
    return run(() => invoke('set_activity_type_archived', { id, archived }));
  }

  function usageFor(id: number): number {
    return typeUsage.find((u: any) => u.id === id)?.entry_count ?? 0;
  }

  // Active types grouped under their category, so the daily picker and manage panel stay scannable.
  let typesByCategory = $derived(
    categories.map((c: any) => ({
      cat: c,
      types: activityTypes.filter((t: any) => t.category_id === c.id && !t.archived),
    }))
  );
  let archivedTypes = $derived(activityTypes.filter((t: any) => t.archived));

  function goDay(d: string) { flushPendingFatigueSaves(); selectedDate = d; pushDate(selectedDate); loadDayActivities(); loadExposures(); loadNotes(); }
  function prevDay() { goDay(shiftISO(selectedDate, -1)); }
  function nextDay() { goDay(shiftISO(selectedDate, 1)); }

  // ── Health notes (appointments, tests…) — shown as markers on the dashboard Timeline ──
  const NOTE_TYPES = [
    { key: 'appointment', label: 'Appointment' },
    { key: 'test', label: 'Test' },
    { key: 'other', label: 'Other' },
  ];
  const noteTypeLabel = (k: string) => NOTE_TYPES.find((t) => t.key === k)?.label ?? 'Other';
  let notes = $state<any[]>([]);
  let noteType = $state('appointment');
  let noteTitle = $state('');
  let noteBody = $state('');
  let noteHide = $state(false);
  let editingNoteId = $state<number | null>(null);
  let noteBusy = $state(false);

  async function loadNotes() {
    const date = selectedDate;
    const list = await invoke<any[]>('get_health_notes_for_date', { date });
    if (date === selectedDate) notes = list;
  }

  function resetNoteForm() {
    editingNoteId = null; noteType = 'appointment'; noteTitle = ''; noteBody = ''; noteHide = false;
  }

  function editNote(n: any) {
    editingNoteId = n.id; noteType = n.note_type; noteTitle = n.title; noteBody = n.body ?? ''; noteHide = n.hide_from_timeline;
  }

  async function saveNote() {
    if (!noteTitle.trim() || noteBusy) return;
    noteBusy = true;
    try {
      if (editingNoteId != null) {
        await invoke('update_health_note', { id: editingNoteId, noteType, title: noteTitle, body: noteBody || null, hideFromTimeline: noteHide });
      } else {
        await invoke('add_health_note', { logDate: selectedDate, noteType, title: noteTitle, body: noteBody || null, hideFromTimeline: noteHide });
      }
      resetNoteForm();
      await loadNotes();
    } catch (e) {
      showToast(String(e), 'error');
    } finally {
      noteBusy = false;
    }
  }

  async function removeNote(n: any) {
    const ok = await confirmAction({ title: 'Delete this note?', message: `"${n.title}" will be removed.`, confirmLabel: 'Delete' });
    if (!ok) return;
    await invoke('delete_health_note', { id: n.id });
    if (editingNoteId === n.id) resetNoteForm();
    await loadNotes();
  }

  // ── Exposures of note ──
  // Free text, with earlier descriptions offered back (datalist) so "Dust" is spelt the same
  // way each time. Photos can be picked or dropped onto the entry field (they attach to the
  // new entry) or onto an existing entry (they attach to that one).
  let exposures = $state<any[]>([]);
  let expHide = $state(false);
  let expSuggestions = $state<string[]>([]);
  let expText = $state('');
  let expTime = $state('');
  let pendingFiles = $state<File[]>([]);
  let expBusy = $state(false);
  let dragTarget = $state<number | 'new' | null>(null);
  let viewingAttachment = $state<number | null>(null);

  async function loadExposures() {
    const date = selectedDate;
    const [list, suggestions] = await Promise.all([
      invoke<any[]>('get_exposures_for_date', { date }),
      invoke<string[]>('list_exposure_descriptions'),
    ]);
    if (date !== selectedDate) return;
    exposures = list;
    expSuggestions = suggestions;
  }

  function imagesFrom(list: FileList | null | undefined): File[] {
    const files = [...(list ?? [])];
    const images = files.filter(isImageFile);
    if (images.length < files.length) showToast('Only image files can be attached', 'error');
    return images;
  }

  async function attach(exposureId: number, files: File[]) {
    for (const f of files) {
      const img = await prepareImage(f);
      await invoke('add_exposure_attachment', {
        exposureId,
        fileName: img.fileName,
        mimeType: img.mimeType,
        dataBase64: img.dataBase64,
      });
    }
  }

  async function addExposure() {
    const text = expText.trim();
    if (!text) {
      if (pendingFiles.length) showToast('Describe the exposure before saving the photo', 'error');
      return;
    }
    expBusy = true;
    try {
      const id = await invoke<number>('add_exposure', { logDate: selectedDate, timeTaken: expTime || null, description: text, hideFromTimeline: expHide });
      await attach(id, pendingFiles);
      expText = ''; expHide = false;
      expTime = '';
      pendingFiles = [];
    } catch (e) {
      showToast(`Couldn't save: ${e}`, 'error');
    } finally {
      expBusy = false;
      await loadExposures();
    }
  }

  async function attachToExisting(exposureId: number, files: File[]) {
    if (!files.length) return;
    expBusy = true;
    try {
      await attach(exposureId, files);
      showToast(files.length === 1 ? 'Photo attached' : `${files.length} photos attached`);
    } catch (e) {
      showToast(`Couldn't attach: ${e}`, 'error');
    } finally {
      expBusy = false;
      await loadExposures();
    }
  }

  async function toggleExposureHidden(ex: any) {
    await invoke('set_exposure_hidden', { id: ex.id, hidden: !ex.hide_from_timeline });
    await loadExposures();
  }

  async function removeExposure(ex: any) {
    const n = ex.attachments.length;
    const ok = await confirmAction({
      title: 'Delete this exposure?',
      message: n
        ? `"${ex.description}" and its ${n === 1 ? 'photo' : `${n} photos`} will be removed.`
        : `"${ex.description}" will be removed.`,
      confirmLabel: 'Delete',
    });
    if (!ok) return;
    await invoke('delete_exposure', { id: ex.id });
    await loadExposures();
  }

  async function removeAttachment(a: any) {
    const ok = await confirmAction({ title: 'Remove this photo?', message: a.file_name, confirmLabel: 'Remove' });
    if (!ok) return;
    await invoke('delete_exposure_attachment', { id: a.id });
    await loadExposures();
  }

  function onDragOver(e: DragEvent, target: number | 'new') {
    if (!e.dataTransfer?.types.includes('Files')) return;
    e.preventDefault();
    e.dataTransfer.dropEffect = 'copy';
    dragTarget = target;
  }
  function onDragLeave(e: DragEvent) {
    // Moving onto a child of the same drop zone isn't leaving it.
    if (!(e.currentTarget as Node).contains(e.relatedTarget as Node | null)) dragTarget = null;
  }
  function onDrop(e: DragEvent, target: number | 'new') {
    e.preventDefault();
    dragTarget = null;
    const files = imagesFrom(e.dataTransfer?.files);
    if (target === 'new') pendingFiles = [...pendingFiles, ...files];
    else attachToExisting(target, files);
  }

  function fmtSize(bytes: number): string {
    return bytes >= 1_048_576 ? `${(bytes / 1_048_576).toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
  }

  let dayTotals = $derived.by(() => {
    const byKey = new Map<string, any>();
    for (const entry of entries) {
      const t = getType(entry.activity_type_id);
      const exertion = isNoExertionType(t)
        ? 0
        : Number(entry.exertion ?? t?.default_exertion ?? legacyExertion(entry.energy_cost ?? t?.default_energy_cost));
      const key = `${entry.activity_type_id}:${exertion}:${entry.secondary_type_id ?? 0}:${entry.physical_score ?? ''}:${entry.social_score ?? ''}:${entry.cognitive_score ?? ''}:${entry.sensory_score ?? ''}`;
      const current = byKey.get(key) ?? { ...entry, exertion, duration_hours: 0 };
      current.duration_hours += Number(entry.duration_hours) || 0;
      byKey.set(key, current);
    }
    return [...byKey.values()].sort((a, b) => b.duration_hours - a.duration_hours);
  });

  let loadBuckets = $derived.by(() => {
    const { physical, social, cognitive, sensory, total } = computeDayLoad(entries, activityTypes, categories);
    const scale = Math.max(total > 0 ? Math.max(physical, social, cognitive, sensory) : 1, 0.001);
    const pct = (v: number) => Math.round((v / scale) * 100) + '%';
    const values: Record<string, number> = { physical, social, cognitive, sensory };
    const pcts: Record<string, string> = {
      physical: pct(physical),
      social: pct(social),
      cognitive: pct(cognitive),
      sensory: pct(sensory),
    };
    const top = [...LOAD_AREAS].sort((a, b) => values[b.key] - values[a.key])[0];
    const tag = total <= 0 ? 'Light day' : `${top.label}-heavy`;
    return { physical, social, cognitive, sensory, total, values, pcts, tag };
  });
</script>

{#snippet slotRow(slotIdx: number, nextSlotIdx: number | null)}
  {@const typeId = slotMap[slotIdx] ?? null}
  {@const actType = typeId != null ? getType(typeId) : undefined}
  {@const cat = actType ? getCategory(actType.category_id) : undefined}
  {@const secType = secondaryMap[slotIdx] != null ? getType(secondaryMap[slotIdx]) : undefined}
  {@const color = typeId != null ? slotAreaColor(slotIdx) : null}
  {@const effectiveExertion = slotEffectiveExertion(slotIdx)}
  {@const tier = energyTier(actType, cat, effectiveExertion)}
  {@const defaultExertion = effectiveTypeExertion(actType)}
  {@const showSecond = typeId != null && (secondaryMap[slotIdx] != null || secondPick === slotIdx)}
  <div class="slot-row {tier}" class:filled={typeId != null} class:hour-mark={slotIdx % 2 === 0}>
    <span class="slot-time" class:half={slotIdx % 2 === 1}>{slotLabel(slotIdx)}</span>
    <span class="slot-dot" style:background={color ?? 'transparent'} class:on={color != null && color !== 'transparent'}></span>
    <div class="slot-picks">
      <div class="slot-select-wrap">
        <select
          class="slot-select"
          class:empty={typeId == null}
          value={typeId != null ? String(typeId) : ''}
          onchange={(e) => handleSlotChange(slotIdx, e)}
          aria-label="Activity at {slotLabel(slotIdx)}"
        >
          <option value="">—</option>
          <option value={FATIGUE_OPTION}>+ Fatigue Rating</option>
          {#each typesByCategory as group (group.cat.id)}
            {#if group.types.length}
              <optgroup label={group.cat.name}>
                {#each group.types as t (t.id)}
                  <option value={String(t.id)}>{t.name}</option>
                {/each}
              </optgroup>
            {/if}
          {/each}
          {#if actType?.archived}
            <optgroup label="Archived">
              <option value={String(actType.id)}>{actType.name} (archived)</option>
            </optgroup>
          {/if}
        </select>
        <span class="slot-chevron">▾</span>
      </div>
      {#if showSecond}
        <div class="slot-select-wrap second">
          <select
            id="slot-second-{slotIdx}"
            class="slot-select slot-second"
            value={secondaryMap[slotIdx] != null ? String(secondaryMap[slotIdx]) : ''}
            onchange={(e) => setSlotSecondary(slotIdx, e.currentTarget.value)}
            aria-label="Second activity at {slotLabel(slotIdx)}"
            title="Optional second activity in the same 30 minutes — each area takes the higher score of the two"
          >
            <option value="">+ second activity…</option>
            {#each typesByCategory as group (group.cat.id)}
              {#if group.types.length}
                <optgroup label={group.cat.name}>
                  {#each group.types.filter((t) => t.id !== typeId) as t (t.id)}
                    <option value={String(t.id)}>{t.name}</option>
                  {/each}
                </optgroup>
              {/if}
            {/each}
            {#if secType?.archived}
              <optgroup label="Archived">
                <option value={String(secType.id)}>{secType.name} (archived)</option>
              </optgroup>
            {/if}
          </select>
          <span class="slot-chevron">▾</span>
        </div>
      {/if}
    </div>
    {#if typeId != null && !isNoExertionType(actType)}
      <select
        class="slot-exertion"
        value={slotExertion(slotIdx) ?? ''}
        onchange={(e) => setSlotExertion(slotIdx, e.currentTarget.value)}
        aria-label="Exertion for {actType?.name ?? 'activity'} at {slotLabel(slotIdx)}"
        title="Exertion: Auto uses the activity default ({defaultExertion}); 1 = very light, 5 = very hard"
      >
        <option value="">{slotExertion(slotIdx) == null ? `Auto · ${effectiveExertion}` : `Default · ${defaultExertion}`}</option>
        {#each EXERTIONS as level}<option value={level.value}>{level.value} · {level.label.split(' · ')[1]}</option>{/each}
      </select>
    {/if}
    <div class="slot-actions">
      {#if typeId != null}
        <button
          class="slot-btn mix-btn"
          class:active={scoreMap[slotIdx] != null}
          class:open={mixOpen === slotIdx}
          onclick={() => (mixOpen = mixOpen === slotIdx ? null : slotIdx)}
          aria-label="Adjust load mix for {actType?.name ?? 'activity'} at {slotLabel(slotIdx)}"
          title={scoreMap[slotIdx] != null ? 'Load mix: custom scores for this slot' : 'Load mix: adjust the four area scores for this slot'}
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M4 7h10M18 7h2M4 17h2M10 17h10"/><circle cx="16" cy="7" r="2"/><circle cx="8" cy="17" r="2"/></svg>
        </button>
        {#if secondaryMap[slotIdx] == null && secondPick !== slotIdx}
          <button
            class="slot-btn"
            onclick={() => openSecondPicker(slotIdx)}
            aria-label="Add a second activity at {slotLabel(slotIdx)}"
            title="Add a second activity in this slot (load takes the higher score per area)"
          >
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>
          </button>
        {/if}
        {#if nextSlotIdx !== null}
          <button
            class="slot-btn"
            onclick={() => commitSlot(nextSlotIdx, typeId, slotExertion(slotIdx), secondaryMap[slotIdx] ?? null, scoreMap[slotIdx] ?? null)}
            aria-label="Copy to {slotLabel(nextSlotIdx)}"
            title="Copy to {slotLabel(nextSlotIdx)}"
          >
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M7 14l5 5 5-5"/></svg>
          </button>
        {/if}
        <button
          class="slot-btn clear"
          onclick={() => commitSlot(slotIdx, null)}
          aria-label="Clear {slotLabel(slotIdx)}"
          title="Clear slot"
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </button>
      {/if}
    </div>
  </div>
  {#if mixOpen === slotIdx && typeId != null}
    {@const mix = slotScores(slotIdx)}
    {@const overridden = scoreMap[slotIdx] != null}
    <div class="mix-row">
      <span class="mix-badge">Load mix</span>
      <div class="mix-fields">
        {#each LOAD_AREAS as area (area.key)}
          <label class="mix-field" title={`${area.label} score for this slot (0 = none, 3 = normal, 5 = very high)`}>
            <span class="mix-area">{area.short}</span>
            <select
              class="mix-select"
              value={String(mix[area.key])}
              onchange={(e) => setMixScore(slotIdx, area.key, e.currentTarget.value)}
              aria-label={`${area.label} score for this slot`}
            >
              {#each [0, 1, 2, 3, 4, 5] as n (n)}<option value={String(n)}>{n}</option>{/each}
            </select>
          </label>
        {/each}
      </div>
      {#if overridden}<span class="mix-pill">custom</span>{/if}
      <button class="mix-reset" onclick={() => resetMix(slotIdx)} disabled={!overridden} title="Back to the category scores">Reset</button>
      <span class="mix-source">{actType?.name ?? ''}{#if secType} + {secType.name}{/if}</span>
    </div>
  {/if}
  {#if fatigueMap[slotIdx] !== undefined}
    <div class="fatigue-row">
      <span class="fatigue-badge">Fatigue</span>
      <div class="fatigue-input-wrap">
        <input
          id="fatigue-input-{slotIdx}"
          class="fatigue-input"
          type="number"
          min="0"
          max="10"
          step="0.1"
          inputmode="decimal"
          placeholder="0.0 – 10.0"
          value={fatigueMap[slotIdx] ?? ''}
          oninput={(e) => onFatigueInput(slotIdx, e.currentTarget.value)}
          onchange={(e) => saveFatigue(slotIdx, e.currentTarget.value)}
          onkeydown={(e) => { if (e.key === 'Enter') (e.currentTarget as HTMLInputElement).blur(); }}
          aria-label="Fatigue rating at {slotLabel(slotIdx)}"
        />
        <span class="fatigue-unit">/ 10</span>
      </div>
      <div class="slot-actions">
        <button
          class="slot-btn clear"
          onclick={() => removeFatigue(slotIdx)}
          aria-label="Remove fatigue rating at {slotLabel(slotIdx)}"
          title="Remove fatigue rating"
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
        </button>
      </div>
    </div>
  {/if}
{/snippet}

<div class="page-header">
  <div>
    <div class="page-title">Activity</div>
    <div class="page-subtitle">Pick an activity for each 30 minutes — load is totalled automatically</div>
  </div>
  <div class="header-actions">
    <button
      class="export-toggle-btn"
      class:active={showExport}
      onclick={() => {
        showExport = !showExport;
        if (showExport) setExportPreset(7);
      }}
    >
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 4v11M7 11l5 4 5-4M5 20h14"/></svg>
      Export Excel
    </button>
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

{#if showExport}
  <div class="export-bar">
    <div class="export-bar-left">
      <div class="export-bar-title">Export schedule to Excel (.xlsx)</div>
      <div class="export-bar-sub">One day per column, shaded green to red by exertion 1–5, with AM / Midday / PM fatigue rows.</div>
    </div>
    <div class="export-bar-controls">
      <div class="export-presets">
        <button class="preset-chip" onclick={() => setExportPreset(7)}>7 days</button>
        <button class="preset-chip" onclick={() => setExportPreset(14)}>14 days</button>
        <button class="preset-chip" onclick={() => setExportPreset(30)}>30 days</button>
        <button class="preset-chip" onclick={() => setExportPreset('week')}>This week</button>
      </div>
      <div class="export-dates">
        <label class="date-label">From <input type="date" bind:value={exportFrom} max={exportTo || today} class="date-input" /></label>
        <label class="date-label">To <input type="date" bind:value={exportTo} min={exportFrom} max={today} class="date-input" /></label>
        <button class="add-btn" onclick={runExportXlsx} disabled={exportingXlsx || !exportFrom || !exportTo || exportFrom > exportTo}>
          {exportingXlsx ? 'Exporting…' : 'Export .xlsx'}
        </button>
        <button class="note-cancel" onclick={() => (showExport = false)}>Cancel</button>
      </div>
    </div>
  </div>
{/if}

<div class="two-col">
  <div class="col">
    <div class="list-card">
      <div class="list-header">
        <div class="list-head-left">
          <span class="card-heading">Daily schedule</span>
          <div class="energy-legend">
            <span class="leg-pill tier-low">1–2 Light</span>
            <span class="leg-pill tier-medium">3 Moderate</span>
            <span class="leg-pill tier-high">4–5 Hard</span>
            <span class="leg-pill tier-sleep">Sleep</span>
          </div>
        </div>
        <span class="list-count">
          {#if filledCount > 0}
            {fmtHours(filledCount * 0.5)} h logged
          {:else if entries.length > 0}
            {fmtHours(totalEntryHours)} h (totals)
          {:else}
            No slots logged
          {/if}
        </span>
      </div>
      {#if loading}
        <p class="empty-list">Loading…</p>
      {:else}
        {#if isLegacyDay}
          <div class="legacy-note">
            <strong>Earlier totals:</strong>
            {entries.map((e) => `${getType(e.activity_type_id)?.name ?? 'Unknown'} (${fmtHours(e.duration_hours)} h)`).join(', ')}.
            Selecting any 30-min slot replaces this day's totals with your slots.
          </div>
        {/if}

        <div class="slots-list">
          {#each DAY_SLOTS as slotIdx, i (slotIdx)}
            {@render slotRow(slotIdx, i + 1 < DAY_SLOTS.length ? DAY_SLOTS[i + 1] : null)}
          {/each}
        </div>

        <div class="overnight-section">
          <button
            class="overnight-toggle"
            onclick={() => (showOvernight = !showOvernight)}
            aria-expanded={showOvernight}
          >
            <span class="overnight-left">
              <span class="overnight-chevron" class:open={showOvernight}>▸</span>
              <span class="overnight-title">Overnight · 11:00 PM – 6:00 AM</span>
            </span>
            {#if overnightFilledCount > 0}
              <span class="overnight-badge">{overnightFilledCount} logged</span>
            {:else}
              <span class="overnight-hint">{showOvernight ? 'Hide' : 'Show'}</span>
            {/if}
          </button>
          {#if showOvernight}
            <div class="slots-list overnight-slots">
              {#each NIGHT_SLOTS as slotIdx, i (slotIdx)}
                {@render slotRow(slotIdx, i + 1 < NIGHT_SLOTS.length ? NIGHT_SLOTS[i + 1] : null)}
              {/each}
            </div>
          {/if}
        </div>
      {/if}
    </div>
  </div>

  <div class="col">
    <div class="card">
      <div>
        <div class="card-heading">Today's load</div>
        <div class="card-subtitle">From the activities logged</div>
      </div>
      <div class="load-bars">
        {#each LOAD_AREAS as area (area.key)}
          <div class="load-item">
            <div class="load-header">
              <span class="load-name"><span class="load-swatch" style="background:{area.color};"></span>{area.label}</span>
              <span class="load-val">{loadBuckets.values[area.key].toFixed(1)}</span>
            </div>
            <div class="bar-track"><div class="bar-fill" style="width:{loadBuckets.pcts[area.key]};background:{area.color};"></div></div>
          </div>
        {/each}
      </div>
      <div class="total-box">
        <div>
          <div class="total-label">Total load</div>
          <div class="total-val">{loadBuckets.total.toFixed(1)}</div>
        </div>
        <span class="total-tag">{loadBuckets.tag}</span>
      </div>
      {#if entries.length > 0}
        <div class="day-totals">
          {#each dayTotals as e (`${e.activity_type_id}:${e.exertion}:${e.secondary_type_id ?? 0}:${e.physical_score ?? ''}:${e.social_score ?? ''}:${e.cognitive_score ?? ''}:${e.sensory_score ?? ''}`)}
            {@const t = getType(e.activity_type_id)}
            {@const sec = e.secondary_type_id != null ? getType(e.secondary_type_id) : undefined}
            {@const noLoad = e.exertion === 0 || isNoExertionType(t)}
            {@const hasMix = e.physical_score != null || e.social_score != null || e.cognitive_score != null || e.sensory_score != null}
            {@const dom = dominantArea(entryMix(e))}
            <span class="day-total-chip" title={noLoad ? 'Sleep adds no exertion load' : `Exertion ${e.exertion} of 5`}>
              <span class="chip-dot" style:background={areaColor(dom)}></span>
              {#if noLoad}
                {t?.name ?? 'Unknown'}{#if sec} + {sec.name}{/if} <strong>{fmtHours(e.duration_hours)} h</strong>
              {:else}
                {t?.name ?? 'Unknown'}{#if sec} + {sec.name}{/if} <strong>{fmtHours(e.duration_hours)} h · {e.exertion}/5</strong>{#if hasMix} <span class="mix-tag">mix</span>{/if}
              {/if}
            </span>
          {/each}
        </div>
      {/if}
      <div class="load-note">
        Each area's load = hours &times; the category's area score &times; the exertion factor. Both use the
        same curve (0:&nbsp;none, 1:&nbsp;0.5, 2:&nbsp;0.7, 3:&nbsp;1.0, 4:&nbsp;1.5, 5:&nbsp;2.0; Sleep adds 0), so a score of 3 is
        normal weight. A slot can add a second activity (each area takes the higher score of the two) and
        adjust any of its four scores for that slot only. The same figures drive the
        <a href="/pacing">Pacing</a> charts.
      </div>
    </div>

    <div class="card exp-card">
      <div>
        <div class="card-heading">Exposures of note</div>
        <div class="card-subtitle">Dust, mould, fumes, cut grass &mdash; anything worth tracking</div>
      </div>

      {#if exposures.length}
        <div class="exp-list">
          {#each exposures as ex (ex.id)}
            <div
              class="exp-row" class:drag-over={dragTarget === ex.id}
              role="group" aria-label={ex.description}
              ondragover={(e) => onDragOver(e, ex.id)} ondragleave={onDragLeave} ondrop={(e) => onDrop(e, ex.id)}
            >
              <div class="exp-main">
                {#if ex.time_taken}<span class="exp-time">{ex.time_taken}</span>{/if}
                <span class="exp-desc">{ex.description}</span>
                {#if ex.hide_from_timeline}<span class="hidden-tag">Hidden from timeline</span>{/if}
              </div>
              {#each ex.attachments as a (a.id)}
                <span class="att-chip">
                  <button class="att-open" onclick={() => (viewingAttachment = a.id)} title="{a.file_name} ({fmtSize(a.size_bytes)})" aria-label="View {a.file_name}">
                    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M21 11.5l-8.6 8.6a5 5 0 0 1-7.1-7.1l8.6-8.6a3.3 3.3 0 0 1 4.7 4.7l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4l7.9-7.9"/></svg>
                  </button>
                  <button class="att-x" onclick={() => removeAttachment(a)} aria-label="Remove {a.file_name}" title="Remove photo">
                    <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
                  </button>
                </span>
              {/each}
              <label class="exp-icon" title="Attach a photo">
                <input type="file" accept="image/*,.heic,.heif" multiple hidden
                  onchange={(e) => { attachToExisting(ex.id, imagesFrom(e.currentTarget.files)); e.currentTarget.value = ''; }} />
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M12 5v14M5 12h14"/></svg>
              </label>
              <button class="exp-icon" class:active={ex.hide_from_timeline} onclick={() => toggleExposureHidden(ex)}
                aria-label={ex.hide_from_timeline ? 'Show on timeline' : 'Hide from timeline'}
                title={ex.hide_from_timeline ? 'Hidden from timeline — click to show' : 'Hide from timeline'}>
                {#if ex.hide_from_timeline}<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M3 3l18 18M10.6 5.1A10 10 0 0 1 12 5c6 0 9.5 7 9.5 7a17 17 0 0 1-3 3.8M6.6 6.6A17 17 0 0 0 2.5 12S6 19 12 19a9.7 9.7 0 0 0 4.4-1"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/></svg>{:else}<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M2.5 12S6 5 12 5s9.5 7 9.5 7-3.5 7-9.5 7-9.5-7-9.5-7z"/><circle cx="12" cy="12" r="3"/></svg>{/if}
              </button>
              <button class="exp-icon" onclick={() => removeExposure(ex)} aria-label="Delete exposure" title="Delete">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg>
              </button>
            </div>
          {/each}
        </div>
      {/if}

      <div
        class="exp-add" class:drag-over={dragTarget === 'new'}
        role="group" aria-label="New exposure"
        ondragover={(e) => onDragOver(e, 'new')} ondragleave={onDragLeave} ondrop={(e) => onDrop(e, 'new')}
      >
        <div class="exp-fields">
          <input
            class="exp-input" list="exposure-suggestions" placeholder="e.g. Dust, paint fumes…"
            bind:value={expText} onkeydown={(e) => { if (e.key === 'Enter') addExposure(); }}
            aria-label="Exposure"
          />
          <datalist id="exposure-suggestions">
            {#each expSuggestions as s}<option value={s}></option>{/each}
          </datalist>
          <input class="exp-time-input" type="time" bind:value={expTime} aria-label="Time (optional)" title="Time (optional)" />
          <label class="exp-icon attach" title="Attach a photo (or drop one here)">
            <input type="file" accept="image/*,.heic,.heif" multiple hidden
              onchange={(e) => { pendingFiles = [...pendingFiles, ...imagesFrom(e.currentTarget.files)]; e.currentTarget.value = ''; }} />
            <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M21 11.5l-8.6 8.6a5 5 0 0 1-7.1-7.1l8.6-8.6a3.3 3.3 0 0 1 4.7 4.7l-8.6 8.6a1.7 1.7 0 0 1-2.4-2.4l7.9-7.9"/></svg>
          </label>
          <button class="add-btn" onclick={addExposure} disabled={!expText.trim() || expBusy}>Add</button>
        </div>
        {#if pendingFiles.length}
          <div class="pending">
            {#each pendingFiles as f, i}
              <span class="pending-chip">
                {f.name}
                <button onclick={() => (pendingFiles = pendingFiles.filter((_, j) => j !== i))} aria-label="Remove {f.name}">
                  <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
                </button>
              </span>
            {/each}
          </div>
        {/if}
        <div class="exp-foot">
          <label class="hide-check"><input type="checkbox" bind:checked={expHide} /> Hide from timeline</label>
          <div class="drop-hint">{dragTarget === 'new' ? 'Drop to attach' : 'Drop a photo here to attach it'}</div>
        </div>
      </div>
    </div>

    <div class="card exp-card">
      <div>
        <div class="card-heading">Health notes</div>
        <div class="card-subtitle">Appointments, tests and anything else to mark on the dashboard Timeline</div>
      </div>

      {#if notes.length}
        <div class="exp-list">
          {#each notes as n (n.id)}
            <div class="exp-row note-row" class:editing={editingNoteId === n.id}>
              <div class="note-main">
                <div class="exp-main">
                  <span class="note-type {n.note_type}">{noteTypeLabel(n.note_type)}</span>
                  <span class="exp-desc">{n.title}</span>
                  {#if n.hide_from_timeline}<span class="hidden-tag">Hidden from timeline</span>{/if}
                </div>
                {#if n.body}<div class="note-body">{n.body}</div>{/if}
              </div>
              <button class="exp-icon" onclick={() => editNote(n)} aria-label="Edit note" title="Edit">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round"><path d="M4 20h4L19 9l-4-4L4 16v4zM14 6l4 4"/></svg>
              </button>
              <button class="exp-icon" onclick={() => removeNote(n)} aria-label="Delete note" title="Delete">
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13"/></svg>
              </button>
            </div>
          {/each}
        </div>
      {/if}

      <div class="exp-add" role="group" aria-label={editingNoteId != null ? 'Edit note' : 'New note'}>
        <div class="exp-fields">
          <select class="note-type-select" bind:value={noteType} aria-label="Note type">
            {#each NOTE_TYPES as t}<option value={t.key}>{t.label}</option>{/each}
          </select>
          <input class="exp-input" placeholder="e.g. GP appt — Dr Ho" bind:value={noteTitle} aria-label="Title" />
        </div>
        <textarea class="note-textarea" rows="2" placeholder="Note (optional)" bind:value={noteBody} aria-label="Note"></textarea>
        <div class="note-actions">
          <label class="hide-check"><input type="checkbox" bind:checked={noteHide} /> Hide from timeline</label>
          {#if editingNoteId != null}<button class="note-cancel" onclick={resetNoteForm}>Cancel</button>{/if}
          <button class="add-btn" onclick={saveNote} disabled={!noteTitle.trim() || noteBusy}>{editingNoteId != null ? 'Save' : 'Add'}</button>
        </div>
      </div>
    </div>
  </div>
</div>

{#if viewingAttachment !== null}
  <AttachmentViewer attachmentId={viewingAttachment} onclose={() => (viewingAttachment = null)} />
{/if}

<div class="manage-card">
  <button class="manage-toggle" onclick={() => { showManage = !showManage; if (showManage) reloadDefinitions(); }}>
    <div class="manage-left">
      <span class="manage-icon">
        <svg width="17" height="17" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round"><path d="M4 8h16M4 16h16"/><circle cx="14" cy="8" r="2.4"/><circle cx="9" cy="16" r="2.4"/></svg>
      </span>
      <div>
        <div class="card-heading">Manage activities &amp; categories</div>
        <div class="card-subtitle">{activityTypes.length} activities in {categories.length} categories &middot; add, rename, retune or remove</div>
      </div>
    </div>
    <span class="manage-label">{showManage ? 'Hide' : 'Show'}</span>
  </button>

  {#if showManage}
    <div class="manage-content">
      {#if manageError}
        <div class="manage-error">{manageError}</div>
      {/if}

      <div class="manage-section">
        <div class="section-heading">Categories</div>
        <div class="section-note">
          Each category has a 0–5 score for Physical, Social, Cognitive and Sensory load (0 = that
          area draws nothing, 3 = normal weight, 5 = very high). Load in an area = hours &times; area
          score &times; exertion factor. These defaults apply to your whole history &mdash; past days are
          recomputed from them, never rewritten; a slot can add a second activity (each area takes
          the higher score of the two) or override its four scores for that slot only.
        </div>
        <div class="grid-head cat-grid">
          <span>Name</span><span>Phys</span><span>Soc</span><span>Cog</span><span>Sens</span><span></span>
        </div>
        {#each categories as cat (cat.id)}
          <div class="grid-row cat-grid">
            <input class="cell-input" bind:value={cat.name} onchange={() => saveCategory(cat)} aria-label="Category name" />
            <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={cat.physical_score} onchange={() => saveCategory(cat)} aria-label="Physical score (0–5)" title="Physical load score 0–5" />
            <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={cat.social_score} onchange={() => saveCategory(cat)} aria-label="Social score (0–5)" title="Social load score 0–5" />
            <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={cat.cognitive_score} onchange={() => saveCategory(cat)} aria-label="Cognitive score (0–5)" title="Cognitive load score 0–5" />
            <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={cat.sensory_score} onchange={() => saveCategory(cat)} aria-label="Sensory score (0–5)" title="Sensory load score 0–5" />
            <button class="del-btn" onclick={() => removeCategory(cat.id)} aria-label="Delete category" title="Delete category">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
            </button>
          </div>
        {/each}
        <div class="grid-row cat-grid add">
          <input class="cell-input" placeholder="New category&hellip;" bind:value={newCatName} />
          <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={newCatPhys} aria-label="Physical score (0–5)" />
          <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={newCatSoc} aria-label="Social score (0–5)" />
          <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={newCatCog} aria-label="Cognitive score (0–5)" />
          <input class="cell-input num" type="number" step="1" min="0" max="5" bind:value={newCatSen} aria-label="Sensory score (0–5)" />
          <button class="add-mini" onclick={addCategory} disabled={!newCatName.trim()}>Add</button>
        </div>
      </div>

      <div class="manage-section">
        <div class="section-heading">Activities</div>
        <div class="section-note">
          Default exertion is applied when an activity is first logged (Sleep is always 0 and adds no load). Individual slots can be
          overridden without changing history, and days already logged keep the exertion stored on them. Archive obsolete activities to
          hide them from daily entry without losing historical data.
        </div>
        <div class="grid-head type-grid">
          <span>Name</span><span>Category</span><span>Default exertion</span><span>Logged</span><span></span><span></span>
        </div>
        {#each typesByCategory as group (group.cat.id)}
          {#if group.types.length}
            <div class="group-label">{group.cat.name}</div>
            {#each group.types as t (t.id)}
              {@const used = usageFor(t.id)}
              {@const sleepLocked = String(t.name ?? '').trim().toLowerCase() === 'sleep'}
              <div class="grid-row type-grid">
                <input class="cell-input" bind:value={t.name} onchange={() => saveType(t)} aria-label="Activity name" />
                <select class="cell-input" bind:value={t.category_id} onchange={() => saveType(t)} aria-label="Category">
                  {#each categories as c}<option value={c.id}>{c.name}</option>{/each}
                </select>
                <select
                  class="cell-input"
                  bind:value={t.default_exertion}
                  onchange={() => saveType(t)}
                  disabled={sleepLocked}
                  title={sleepLocked ? 'Sleep is always 0 (adds no load)' : 'Default exertion for new entries'}
                  aria-label="Default exertion"
                >
                  {#each MANAGE_EXERTIONS as level}<option value={level.value}>{level.label}</option>{/each}
                </select>
                <span class="used-count">{used || '\u2014'}</span>
                <button
                  class="archive-btn"
                  onclick={() => setArchived(t.id, true)}
                  title="Hide from daily picker while keeping logged history"
                >Archive</button>
                <button class="del-btn" onclick={() => removeType(t.id)} disabled={used > 0}
                  aria-label="Delete activity"
                  title={used > 0 ? `Logged on ${used} day${used === 1 ? '' : 's'} - archive it instead, or clear those entries first` : 'Delete activity'}>
                  <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
                </button>
              </div>
            {/each}
          {/if}
        {/each}
        {#if archivedTypes.length}
          <div class="group-label archived-group">Archived (hidden from daily picker)</div>
          {#each archivedTypes as t (t.id)}
            {@const used = usageFor(t.id)}
            <div class="grid-row type-grid archived-row">
              <input class="cell-input" bind:value={t.name} onchange={() => saveType(t)} aria-label="Archived activity name" />
              <select class="cell-input" bind:value={t.category_id} onchange={() => saveType(t)} aria-label="Category">
                {#each categories as c}<option value={c.id}>{c.name}</option>{/each}
              </select>
              <select class="cell-input" bind:value={t.default_exertion} onchange={() => saveType(t)} aria-label="Default exertion">
                {#each MANAGE_EXERTIONS as level}<option value={level.value}>{level.label}</option>{/each}
              </select>
              <span class="used-count">{used || '\u2014'}</span>
              <button class="archive-btn restore" onclick={() => setArchived(t.id, false)}>Restore</button>
              <button class="del-btn" onclick={() => removeType(t.id)} disabled={used > 0}
                aria-label="Delete activity"
                title={used > 0 ? `Logged on ${used} day${used === 1 ? '' : 's'} - clear those first` : 'Delete activity'}>
                <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round"><path d="M6 6l12 12M18 6L6 18"/></svg>
              </button>
            </div>
          {/each}
        {/if}
        <div class="grid-row type-grid add">
          <input class="cell-input" placeholder="New activity&hellip;" bind:value={newTypeName} />
          <select class="cell-input" bind:value={newTypeCatId} aria-label="Category">
            <option value={null}>Category&hellip;</option>
            {#each categories as c}<option value={c.id}>{c.name}</option>{/each}
          </select>
          <select class="cell-input" bind:value={newTypeExertion} aria-label="Default exertion">
            {#each MANAGE_EXERTIONS as level}<option value={level.value}>{level.label}</option>{/each}
          </select>
          <span></span>
          <span></span>
          <button class="add-mini" onclick={addType} disabled={!newTypeName.trim() || newTypeCatId == null}>Add</button>
        </div>
      </div>
    </div>
  {/if}
</div>

<style>
  .page-header { display:flex; justify-content:space-between; align-items:flex-start; margin-bottom:22px; gap:16px; flex-wrap:wrap; }
  .page-title { font-family:'Source Serif 4',serif; font-size:30px; font-weight:600; color:var(--tp); letter-spacing:-.01em; }
  .page-subtitle { font-size:13.5px; color:var(--ts); margin-top:3px; }
  .header-actions { display:flex; align-items:center; gap:10px; }
  .day-nav { display:flex; align-items:center; gap:2px; background:var(--card); border:1px solid var(--border); border-radius:999px; padding:4px; box-shadow:var(--shadow); }
  .day-arrow { width:30px;height:30px;border-radius:50%;border:none;background:transparent;color:var(--ts);display:flex;align-items:center;justify-content:center;cursor:pointer; }
  .day-arrow:disabled { color:var(--tm); cursor:not-allowed; }
  .day-label { font-weight:700; font-size:13px; padding:0 6px; min-width:108px; text-align:center; }

  .two-col { display:grid; grid-template-columns:1.5fr 1fr; gap:16px; align-items:start; }
  .col { display:flex; flex-direction:column; gap:16px; }

  .card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:22px; box-shadow:var(--shadow); display:flex; flex-direction:column; gap:16px; }
  .card-heading { font-family:'Source Serif 4',serif; font-size:17px; font-weight:600; color:var(--tp); }
  .card-subtitle { font-size:12.5px; color:var(--ts); margin-top:2px; }

  .list-card { background:var(--card); border:1px solid var(--border); border-radius:18px; padding:8px 0 10px; box-shadow:var(--shadow); }
  .list-header { display:flex; justify-content:space-between; align-items:center; gap:10px; flex-wrap:wrap; padding:14px 20px 12px; }
  .list-head-left { display:flex; align-items:center; gap:12px; flex-wrap:wrap; }
  .list-count { font-size:12px; color:var(--tm); font-weight:600; font-variant-numeric:tabular-nums; }
  .empty-list { color:var(--ts); text-align:center; padding:24px; font-size:13px; }

  .energy-legend { display:flex; align-items:center; gap:5px; }
  .leg-pill { font-size:10.5px; font-weight:700; color:var(--ts); padding:2px 8px; border-radius:999px; border:1px solid var(--border); }

  /* Soft energy-load tints (Sleep stays plain card white) */
  .tier-low { background:#EDF5E8; }
  .tier-medium { background:#FBF3DF; }
  .tier-high { background:#F9EAE5; }
  .tier-sleep { background:var(--card); }
  :global(.dark) .tier-low { background:rgba(163, 201, 138, 0.13); }
  :global(.dark) .tier-medium { background:rgba(217, 169, 92, 0.15); }
  :global(.dark) .tier-high { background:rgba(209, 122, 98, 0.17); }
  :global(.dark) .tier-sleep { background:var(--card); }

  .legacy-note { margin:0 16px 10px; padding:10px 13px; border-radius:11px; background:var(--amber-soft); color:var(--amber-fg); font-size:12px; line-height:1.5; }
  .legacy-note strong { font-weight:700; }

  .slots-list { display:flex; flex-direction:column; }
  .slot-row { display:flex; align-items:center; gap:10px; padding:4px 16px 4px 20px; border-top:1px dashed var(--border); transition:background .12s; }
  .slot-row.hour-mark { border-top:1px solid var(--border); }
  .slot-time { width:66px; flex-shrink:0; font-size:12px; font-weight:700; color:var(--ts); font-variant-numeric:tabular-nums; }
  .slot-time.half { font-weight:500; color:var(--tm); }
  .slot-dot { width:7px; height:7px; border-radius:50%; flex-shrink:0; opacity:0; transition:opacity .12s; }
  .slot-dot.on { opacity:1; }
  .slot-select-wrap { position:relative; flex:1; min-width:0; }
  .slot-picks { flex:1; min-width:0; display:flex; flex-direction:column; gap:2px; }
  .slot-select { width:100%; background:transparent; border:1px solid transparent; border-radius:9px; padding:6px 28px 6px 10px; font-size:13px; font-weight:600; color:var(--tp); cursor:pointer; appearance:none; transition:background .12s, border-color .12s; }
  .slot-select.empty { font-weight:400; color:var(--tm); }
  .slot-select.slot-second { font-size:11.5px; font-weight:600; color:var(--ts); padding:3px 26px 3px 8px; background:var(--inset); border:1px solid var(--border); border-radius:7px; }
  .slot-select-wrap.second .slot-chevron { right:8px; font-size:9px; }
  .slot-select:hover, .slot-select:focus { background:rgba(255,255,255,.55); border-color:var(--border); outline:none; }
  .slot-select.slot-second:hover, .slot-select.slot-second:focus { background:var(--inset); }
  :global(.dark) .slot-select:hover, :global(.dark) .slot-select:focus { background:rgba(255,255,255,.06); }
  .slot-chevron { position:absolute; right:10px; top:50%; transform:translateY(-50%); color:var(--tm); pointer-events:none; font-size:10px; }
  .slot-exertion { width:112px; flex:0 0 auto; background:var(--card); border:1px solid var(--border); border-radius:8px; color:var(--tp); font-size:12px; padding:6px 8px; cursor:pointer; }
  .slot-exertion:focus { outline:2px solid color-mix(in srgb, var(--accent) 35%, transparent); border-color:var(--accent); }
  .slot-row { gap:8px; }
  .slot-actions { width:112px; flex-shrink:0; display:flex; align-items:center; justify-content:flex-end; gap:1px; }
  .slot-btn { width:26px; height:26px; border-radius:7px; border:none; background:transparent; color:var(--tm); display:flex; align-items:center; justify-content:center; cursor:pointer; padding:0; }
  .slot-btn:hover { background:var(--card); color:var(--accent-fg); }
  .slot-btn.clear:hover { color:var(--red-fg); }
  .slot-btn.mix-btn.active { color:var(--accent-fg); }
  .slot-btn.mix-btn { position:relative; }
  .slot-btn.mix-btn.active::before { content:''; position:absolute; top:3px; right:3px; width:5px; height:5px; border-radius:50%; background:var(--accent); }
  .slot-btn.mix-btn.open { background:var(--accent-soft); color:var(--accent-fg); }

  /* Load-mix override row (per slot) */
  .mix-row { display:flex; align-items:center; gap:10px; flex-wrap:wrap; padding:6px 16px 6px 17px; border-top:1px dashed var(--border); border-left:3px solid var(--accent); background:var(--accent-soft); }
  .mix-badge { flex-shrink:0; font-size:11px; font-weight:800; letter-spacing:.04em; text-transform:uppercase; color:var(--accent-fg); }
  .mix-fields { display:flex; align-items:center; gap:8px; flex-wrap:wrap; }
  .mix-field { display:inline-flex; align-items:center; gap:4px; font-size:11px; font-weight:700; color:var(--ts); }
  .mix-area { color:var(--tm); }
  .mix-select { width:44px; background:var(--card); border:1px solid var(--border); border-radius:7px; padding:3px 4px; font-size:12px; font-weight:700; color:var(--tp); cursor:pointer; }
  .mix-select:focus { outline:none; border-color:var(--accent); }
  .mix-pill { font-size:10px; font-weight:800; letter-spacing:.04em; text-transform:uppercase; color:var(--accent-fg); background:var(--card); border:1px solid var(--accent); border-radius:999px; padding:2px 7px; }
  .mix-reset { background:var(--card); border:1px solid var(--border); border-radius:999px; padding:4px 10px; font-size:11px; font-weight:700; color:var(--ts); cursor:pointer; font-family:inherit; }
  .mix-reset:hover:not(:disabled) { color:var(--tp); }
  .mix-reset:disabled { opacity:.4; cursor:not-allowed; }
  .mix-source { font-size:11px; color:var(--tm); margin-left:auto; }
  .mix-tag { font-size:9.5px; font-weight:800; letter-spacing:.04em; text-transform:uppercase; color:var(--accent-fg); background:var(--accent-soft); border-radius:5px; padding:1px 5px; }

  /* Inserted Fatigue Rating row */
  .fatigue-row { display:flex; align-items:center; gap:10px; padding:5px 16px 5px 17px; border-top:1px dashed var(--border); border-left:3px solid var(--peri); background:var(--peri-soft); }
  .fatigue-badge { width:66px; flex-shrink:0; font-size:11px; font-weight:800; letter-spacing:.04em; text-transform:uppercase; color:var(--peri); }
  .fatigue-input-wrap { flex:1; display:flex; align-items:center; gap:7px; }
  .fatigue-input { width:112px; background:var(--card); border:1px solid var(--border); border-radius:8px; padding:5px 9px; font-size:13px; font-weight:700; color:var(--tp); font-variant-numeric:tabular-nums; }
  .fatigue-input:focus { outline:none; border-color:var(--peri); }
  .fatigue-unit { font-size:12px; font-weight:600; color:var(--ts); }

  /* Excel export bar */
  .export-toggle-btn { display:inline-flex; align-items:center; gap:7px; background:var(--card); color:var(--tp); border:1px solid var(--border); border-radius:999px; padding:9px 15px; font-size:12.5px; font-weight:700; cursor:pointer; box-shadow:var(--shadow); }
  .export-toggle-btn:hover, .export-toggle-btn.active { background:var(--accent-soft); color:var(--accent-fg); border-color:var(--accent-soft); }
  .export-bar { background:var(--card); border:1px solid var(--border); border-radius:16px; padding:16px 20px; box-shadow:var(--shadow); margin-bottom:16px; display:flex; flex-direction:column; gap:12px; }
  .export-bar-title { font-family:'Source Serif 4',serif; font-size:16px; font-weight:600; color:var(--tp); }
  .export-bar-sub { font-size:12px; color:var(--ts); margin-top:2px; }
  .export-bar-controls { display:flex; align-items:center; justify-content:space-between; gap:12px; flex-wrap:wrap; }
  .export-presets { display:flex; align-items:center; gap:6px; flex-wrap:wrap; }
  .preset-chip { background:var(--inset); border:1px solid var(--border); border-radius:999px; padding:5px 11px; font-size:11.5px; font-weight:600; color:var(--ts); cursor:pointer; }
  .preset-chip:hover { background:var(--accent-soft); color:var(--accent-fg); border-color:var(--accent-soft); }
  .export-dates { display:flex; align-items:center; gap:10px; flex-wrap:wrap; }
  .date-label { display:inline-flex; align-items:center; gap:6px; font-size:12px; font-weight:700; color:var(--ts); }
  .date-input { background:var(--inset); border:1px solid var(--border); border-radius:10px; padding:7px 10px; font-size:12.5px; color:var(--tp); }

  .overnight-section { border-top:1px solid var(--border); margin-top:4px; }
  .overnight-toggle { width:100%; display:flex; align-items:center; justify-content:space-between; gap:10px; padding:12px 20px; background:transparent; border:none; cursor:pointer; font-family:inherit; text-align:left; color:var(--ts); }
  .overnight-toggle:hover { background:var(--inset); }
  .overnight-left { display:flex; align-items:center; gap:8px; }
  .overnight-chevron { display:inline-block; font-size:12px; color:var(--tm); transition:transform .15s; }
  .overnight-chevron.open { transform:rotate(90deg); }
  .overnight-title { font-size:12.5px; font-weight:700; color:var(--ts); }
  .overnight-hint { font-size:12px; font-weight:600; color:var(--tm); }
  .overnight-badge { font-size:11px; font-weight:700; color:var(--accent-fg); background:var(--accent-soft); padding:2px 9px; border-radius:999px; }

  .day-totals { display:flex; flex-wrap:wrap; gap:6px; }
  .day-total-chip { display:inline-flex; align-items:center; gap:6px; font-size:12px; color:var(--ts); background:var(--inset); border:1px solid var(--border); border-radius:999px; padding:4px 10px; }
  .day-total-chip strong { color:var(--tp); font-weight:700; font-variant-numeric:tabular-nums; }
  .chip-dot { width:7px; height:7px; border-radius:50%; flex-shrink:0; }

  .add-btn { display:inline-flex; align-items:center; gap:6px; background:var(--accent); color:#fff; border:none; border-radius:999px; padding:10px 16px; font-size:13px; font-weight:700; cursor:pointer; white-space:nowrap; }
  .add-btn:disabled { opacity:.5; cursor:not-allowed; }

  .load-bars { display:flex; flex-direction:column; gap:14px; }
  .load-item { display:flex; flex-direction:column; gap:7px; }
  .load-header { display:flex; justify-content:space-between; font-size:12.5px; }
  .load-name { color:var(--tp); font-weight:600; display:inline-flex; align-items:center; gap:7px; }
  .load-swatch { width:9px; height:9px; border-radius:3px; flex-shrink:0; }
  .load-val { color:var(--ts); font-variant-numeric:tabular-nums; font-weight:700; }
  .bar-track { height:9px; border-radius:999px; background:var(--inset); overflow:hidden; }
  .bar-fill { height:100%; border-radius:999px; }

  .total-box { background:var(--inset); border-radius:14px; padding:14px 16px; display:flex; justify-content:space-between; align-items:center; }
  .total-label { font-size:10.5px; letter-spacing:.06em; text-transform:uppercase; font-weight:800; color:var(--ts); }
  .total-val { font-family:'Source Serif 4',serif; font-size:26px; font-weight:600; color:var(--tp); }
  .total-tag { font-size:11.5px; font-weight:700; color:var(--amber-fg); background:var(--amber-soft); padding:4px 11px; border-radius:999px; }

  /* Manage activities & categories */
  .manage-card { background:var(--card); border:1px solid var(--border); border-radius:18px; box-shadow:var(--shadow); overflow:hidden; margin-top:16px; }
  .manage-toggle { width:100%; display:flex; align-items:center; justify-content:space-between; gap:12px; padding:18px 22px; background:transparent; border:none; cursor:pointer; text-align:left; font-family:inherit; }
  .manage-left { display:flex; align-items:center; gap:12px; }
  .manage-icon { width:34px; height:34px; border-radius:10px; background:var(--inset); display:flex; align-items:center; justify-content:center; color:var(--ts); flex-shrink:0; }
  .manage-label { font-size:12.5px; font-weight:700; color:var(--accent-fg); white-space:nowrap; }
  .manage-content { padding:4px 22px 22px; border-top:1px solid var(--border); }
  .manage-error { background:var(--red-soft); color:var(--red-fg); font-size:12.5px; font-weight:600; padding:10px 14px; border-radius:11px; margin-top:14px; }
  .manage-section { margin-top:20px; }
  .section-heading { font-family:'Source Serif 4',serif; font-size:15px; font-weight:600; color:var(--tp); }
  .section-note { font-size:12px; color:var(--tm); line-height:1.55; margin:3px 0 12px; max-width:78ch; }

  .cat-grid { grid-template-columns:1fr 58px 58px 58px 58px 34px; }
  .type-grid { grid-template-columns:1fr 180px 150px 56px 72px 34px; }
  .grid-head, .grid-row { display:grid; gap:10px; align-items:center; }
  .grid-head { padding:0 0 6px; }
  .grid-head span { font-size:10px; letter-spacing:.05em; text-transform:uppercase; font-weight:800; color:var(--tm); }
  .grid-row { padding:4px 0; }
  .grid-row.add { margin-top:8px; padding-top:12px; border-top:1px solid var(--border); }
  .group-label { font-size:11px; font-weight:800; letter-spacing:.04em; text-transform:uppercase; color:var(--ts); margin:14px 0 4px; }
  .group-label.archived-group { color:var(--tm); margin-top:20px; }
  .grid-row.archived-row { opacity:.72; }
  .archive-btn { background:transparent; border:1px solid var(--border); border-radius:8px; padding:6px 8px; font-size:11.5px; font-weight:600; color:var(--ts); cursor:pointer; font-family:inherit; }
  .archive-btn:hover { background:var(--inset); color:var(--tp); }
  .archive-btn.restore { color:var(--accent-fg); border-color:var(--accent-soft); background:var(--accent-soft); }
  .cell-input { width:100%; background:var(--inset); border:1px solid var(--border); border-radius:10px; padding:8px 10px; font-size:13px; color:var(--tp); font-family:inherit; }
  .cell-input.num { text-align:right; font-variant-numeric:tabular-nums; }
  select.cell-input { cursor:pointer; }
  .used-count { font-size:12.5px; color:var(--tm); text-align:right; font-variant-numeric:tabular-nums; }
  .del-btn { display:flex; align-items:center; justify-content:center; width:30px; height:30px; border-radius:9px; background:transparent; border:1px solid var(--border); color:var(--ts); cursor:pointer; }
  .del-btn:hover:not(:disabled) { background:var(--red-soft); color:var(--red-fg); border-color:var(--red-soft); }
  .del-btn:disabled { opacity:.3; cursor:not-allowed; }
  .add-mini { background:var(--accent); color:#fff; border:none; border-radius:10px; padding:8px 12px; font-size:12.5px; font-weight:700; cursor:pointer; font-family:inherit; }
  .add-mini:disabled { opacity:.45; cursor:not-allowed; }
  .load-note { font-size:11.5px; color:var(--ts); line-height:1.5; }

  /* Exposures of note */
  .exp-card { gap:14px; }
  .exp-list { display:flex; flex-direction:column; }
  .exp-row { display:flex; align-items:center; gap:6px; padding:9px 8px; margin:0 -8px; border-top:1px solid var(--border); border-radius:10px; }
  .exp-row:first-child { border-top:none; }
  .exp-row.drag-over { background:var(--accent-soft); outline:2px dashed var(--accent); outline-offset:-2px; }
  .exp-main { flex:1; min-width:0; display:flex; align-items:baseline; gap:8px; }
  .exp-time { font-size:11.5px; font-weight:700; color:var(--ts); font-variant-numeric:tabular-nums; }
  .exp-desc { font-size:13.5px; font-weight:600; color:var(--tp); overflow-wrap:anywhere; }
  .exp-icon { width:28px; height:28px; flex-shrink:0; display:flex; align-items:center; justify-content:center; border-radius:8px; border:1px solid var(--border); background:var(--card); color:var(--ts); cursor:pointer; }
  .exp-icon:hover { background:var(--inset); color:var(--tp); }
  .att-chip { position:relative; flex-shrink:0; }
  .att-open { width:28px; height:28px; display:flex; align-items:center; justify-content:center; border-radius:8px; border:1px solid var(--accent-soft); background:var(--accent-soft); color:var(--accent-fg); cursor:pointer; }
  .att-open:hover { border-color:var(--accent); }
  .att-x { position:absolute; top:-5px; right:-5px; width:15px; height:15px; border-radius:50%; border:1px solid var(--border); background:var(--card); color:var(--tm); display:none; align-items:center; justify-content:center; padding:0; cursor:pointer; }
  .att-chip:hover .att-x { display:flex; }
  .att-x:hover { color:var(--red-fg); }
  .exp-add { display:flex; flex-direction:column; gap:8px; padding:12px; border:1.5px dashed var(--border); border-radius:14px; transition:background .12s, border-color .12s; }
  .exp-add.drag-over { background:var(--accent-soft); border-color:var(--accent); }
  .exp-fields { display:flex; align-items:center; gap:8px; }
  .exp-input { flex:1; min-width:0; background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:9px 12px; font-size:13.5px; color:var(--tp); }
  .exp-time-input { width:92px; background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:8px; font-size:12.5px; color:var(--tp); }
  .exp-icon.attach { width:34px; height:34px; border-radius:10px; }
  .exp-add .add-btn { padding:9px 14px; }
  .pending { display:flex; flex-wrap:wrap; gap:6px; }
  .pending-chip { display:inline-flex; align-items:center; gap:6px; max-width:100%; font-size:11.5px; font-weight:600; color:var(--accent-fg); background:var(--accent-soft); border-radius:999px; padding:4px 6px 4px 10px; }
  .pending-chip button { width:16px; height:16px; border-radius:50%; border:none; background:transparent; color:inherit; display:flex; align-items:center; justify-content:center; cursor:pointer; padding:0; }
  .drop-hint { font-size:11px; color:var(--tm); text-align:center; }
  .exp-icon.active { color:var(--accent-fg); background:var(--accent-soft); border-color:var(--accent-soft); }
  .exp-foot { display:flex; align-items:center; justify-content:space-between; gap:10px; flex-wrap:wrap; }
  .hide-check { display:inline-flex; align-items:center; gap:6px; font-size:12px; font-weight:600; color:var(--ts); cursor:pointer; margin-right:auto; }
  .hide-check input { accent-color:var(--accent); margin:0; }
  .hidden-tag { font-size:10.5px; font-weight:700; color:var(--tm); background:var(--inset); border-radius:6px; padding:2px 7px; flex-shrink:0; white-space:nowrap; }

  /* Health notes */
  .note-row { align-items:flex-start; }
  .note-row.editing { background:var(--accent-soft); }
  .note-main { flex:1; min-width:0; display:flex; flex-direction:column; gap:3px; }
  .note-body { font-size:12.5px; color:var(--ts); line-height:1.45; white-space:pre-wrap; overflow-wrap:anywhere; }
  .note-type { font-size:10.5px; font-weight:800; letter-spacing:.03em; text-transform:uppercase; padding:2px 7px; border-radius:6px; flex-shrink:0; color:var(--ts); background:var(--inset); }
  .note-type.appointment { color:var(--sky); background:var(--sky-soft, var(--inset)); }
  .note-type.test { color:var(--purple); background:var(--purple-soft, var(--inset)); }
  .note-type-select { background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:9px 10px; font-size:13px; color:var(--tp); cursor:pointer; font-family:inherit; }
  .note-textarea { width:100%; box-sizing:border-box; resize:vertical; background:var(--inset); border:1px solid var(--border); border-radius:11px; padding:9px 12px; font-size:13px; color:var(--tp); font-family:inherit; line-height:1.45; }
  .note-actions { display:flex; justify-content:flex-end; gap:8px; }
  .note-cancel { background:transparent; border:1px solid var(--border); border-radius:999px; padding:9px 14px; font-size:13px; font-weight:700; color:var(--ts); cursor:pointer; font-family:inherit; }
</style>
