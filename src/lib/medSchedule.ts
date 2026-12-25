// Medication repeat schedules for non-daily meds (weekly / monthly jabs).
//
// The due date itself is computed in Rust (`list_medication_due` in
// commands/medications.rs) from the repeat fields and the latest logged dose, so the
// Medication page and the Dashboard banner always agree. This file only labels that
// result and mirrors `add_repeat` for the edit form's live preview.

import { formatDate, formatISODate, shiftISO } from '$lib/formatDate';

export type RepeatUnit = 'day' | 'week' | 'month';

export interface MedicationDue {
  medication_id: number;
  name: string;
  repeat_every: number;
  repeat_unit: RepeatUnit;
  /** The date the count started from (later of the anchor and the latest dose). */
  base_date: string;
  next_due: string;
  /** Days from today to next_due: 0 = due today, negative = overdue, positive = ahead. */
  days_until: number;
  status: 'due' | 'overdue' | 'upcoming';
}

/** "every week", "every 4 weeks", "every month". */
export function repeatLabel(every: number, unit: string): string {
  const n = Math.max(1, Math.round(every));
  const u = unit === 'day' ? 'day' : unit === 'month' ? 'month' : 'week';
  return n === 1 ? `every ${u}` : `every ${n} ${u}s`;
}

/**
 * Date shifted by `every` days/weeks/calendar months — mirrors `add_repeat` in Rust.
 * Months clamp to the last day of the target month (31 Jan + 1 month = 28/29 Feb).
 */
export function addRepeat(dateStr: string, every: number, unit: string): string | null {
  const [y, m, d] = dateStr.split('-').map(Number);
  if (!y || !m || !d) return null;
  const n = Math.round(every);
  if (!(n > 0)) return null;
  if (unit === 'month') {
    const total = y * 12 + (m - 1) + n;
    const ty = Math.floor(total / 12);
    const tm = total % 12;
    const lastDay = new Date(ty, tm + 1, 0).getDate();
    return formatISODate(new Date(ty, tm, Math.min(d, lastDay)));
  }
  const days = unit === 'week' ? n * 7 : unit === 'day' ? n : 0;
  if (!days) return null;
  return shiftISO(dateStr, days);
}

/** The count starts from the later of the anchor and the latest logged dose. */
export function repeatBase(
  anchor: string | null | undefined,
  lastDose: string | null | undefined,
): string | null {
  const a = (anchor ?? '').trim();
  const l = (lastDose ?? '').trim();
  if (a && l) return a > l ? a : l;
  return a || l || null;
}

/** "due today" / "overdue by 5 days" / "due in 3 days" for any dated item. */
export function timingText(status: string, daysUntil: number): string {
  if (status === 'due') return 'due today';
  if (status === 'overdue') {
    const n = Math.abs(daysUntil);
    return `overdue by ${n} day${n === 1 ? '' : 's'}`;
  }
  const n = daysUntil;
  return `due in ${n} day${n === 1 ? '' : 's'}`;
}

/** "due today" / "overdue by 5 days" / "due in 3 days". */
export function dueText(d: MedicationDue): string {
  return timingText(d.status, d.days_until);
}

// ── Planned dose changes (step up / down / cease) ──

export interface MedicationStep {
  id: number;
  medication_id: number;
  medication_name: string;
  dose_unit: string | null;
  /** YYYY-MM-DD the new dose starts. */
  change_date: string;
  action: 'dose' | 'cease';
  new_dose: number | null;
  note: string | null;
  /** Days from today to change_date: 0 = due today, negative = overdue, positive = ahead. */
  days_until: number;
  status: 'due' | 'overdue' | 'upcoming';
}

function fmtDose(n: number | null | undefined): string {
  return n == null ? '—' : String(Math.round(n * 100) / 100);
}

/** "10 mg" (unit optional). */
export function stepDoseLabel(s: Pick<MedicationStep, 'new_dose' | 'dose_unit'>): string {
  const d = fmtDose(s.new_dose);
  return s.dose_unit ? `${d} ${s.dose_unit}` : d;
}

/** Timing of a step against today: "due today" / "overdue by 2 days" / "in 5 days". */
export function stepTimingText(s: MedicationStep): string {
  if (s.status === 'upcoming') {
    const n = s.days_until;
    return `in ${n} day${n === 1 ? '' : 's'}`;
  }
  return timingText(s.status, s.days_until);
}

/** Short badge text on the Medication row. */
export function stepBadgeText(s: MedicationStep): string {
  const dose = stepDoseLabel(s);
  if (s.action === 'cease') {
    if (s.status === 'due') return 'Stop due today';
    if (s.status === 'overdue') return `Stop overdue · ${Math.abs(s.days_until)}d`;
    return `Stop ${formatDate(s.change_date)}`;
  }
  if (s.status === 'due') return `Change to ${dose} today`;
  if (s.status === 'overdue') return `Change to ${dose} overdue`;
  return `Change to ${dose} · ${formatDate(s.change_date)}`;
}

/** One line for the Dashboard banner, e.g. "Prednisolone: change to 10 mg — due today". */
export function stepReminderText(s: MedicationStep): string {
  const target = s.action === 'cease' ? 'stop the medication' : `change to ${stepDoseLabel(s)}`;
  return `${s.medication_name}: ${target} — ${timingText(s.status, s.days_until)}`;
}

/** Short badge text for the Medication row. */
export function dueBadgeText(d: MedicationDue): string {
  if (d.status === 'due') return 'Due today';
  if (d.status === 'overdue') {
    const n = Math.abs(d.days_until);
    return `Overdue · ${n} day${n === 1 ? '' : 's'}`;
  }
  return `Next due ${formatDate(d.next_due)}`;
}
