// Medication supply ("x days left"): one supply per tablet strength / script.
//
// Everything is worked out in Rust (`supply_views` in commands/medications.rs, from the
// doses actually logged) and arrives as a `Supply` from `list_medication_supplies`; this
// file only labels and flags it.

import { todayISO } from '$lib/formatDate';

export interface Supply {
  id: number;
  medication_id: number;
  strength: number | null;
  label: string | null;
  box_size: number | null;
  boxes_per_fill: number;
  warn_days: number;
  repeats_left: number | null;
  needs_script: boolean;
  script_expiry: string | null;
  in_use_since: string;
  on_hand: number;
  per_day: number | null;
  /** 'doses' (recent logged doses) or 'schedule' (the quick-add buttons, while history is short). */
  usage_source: 'doses' | 'schedule' | null;
  usage_days: number;
  days_left: number | null;
  needs_strength: boolean;
}

/** How long before a script's expiry it's flagged. */
export const SCRIPT_WARN_DAYS = 30;

function daysBetween(from: string, to: string): number {
  const a = Date.UTC(+from.slice(0, 4), +from.slice(5, 7) - 1, +from.slice(8, 10));
  const b = Date.UTC(+to.slice(0, 4), +to.slice(5, 7) - 1, +to.slice(8, 10));
  return Math.round((b - a) / 86400000);
}

/** "8 mg", "8 mg · Brand X", or the label alone; '' when it has neither. */
export function supplyName(s: Supply, med: any): string {
  const strength = s.strength != null ? `${s.strength} ${med?.dose_unit || 'mg'}` : '';
  return [strength, s.label ?? ''].filter(Boolean).join(' · ');
}

/** 'out' | 'low' (within the warning window) | 'ok', for colouring the badge. */
export function supplyLevel(s: Supply): 'out' | 'low' | 'ok' {
  if (s.days_left == null) return s.on_hand <= 0 ? 'out' : 'ok';
  if (s.days_left <= 0) return 'out';
  return s.days_left <= s.warn_days ? 'low' : 'ok';
}

/** Days until the script expires (negative once it has), or null when no expiry is set. */
export function scriptDaysLeft(s: Supply): number | null {
  return s.script_expiry ? daysBetween(todayISO(), s.script_expiry) : null;
}

export interface SupplyAlert {
  med: any;
  supply: Supply;
  level: 'out' | 'low';
  text: string;
}

/**
 * What needs doing for one supply of an active med: running out, a new script needed, or
 * the script expiring soon. The Medication page badges and the Dashboard banner both use it.
 */
export function supplyAlerts(med: any, s: Supply): SupplyAlert[] {
  if (!med?.active) return [];
  const out: SupplyAlert[] = [];
  const lvl = supplyLevel(s);
  if (lvl !== 'ok') {
    const d = s.days_left;
    out.push({ med, supply: s, level: lvl, text: d == null || d <= 0 ? 'run out' : `${d} day${d === 1 ? '' : 's'} left` });
  }
  // Flagged early it's a reminder; with the supply also low it's urgent.
  if (s.needs_script) out.push({ med, supply: s, level: lvl !== 'ok' ? 'out' : 'low', text: 'new script needed' });
  const e = scriptDaysLeft(s);
  if (e != null && !s.needs_script && e <= SCRIPT_WARN_DAYS) {
    out.push({
      med, supply: s, level: e <= 7 ? 'out' : 'low',
      text: e < 0 ? 'script expired' : e === 0 ? 'script expires today' : `script expires in ${e} day${e === 1 ? '' : 's'}`,
    });
  }
  return out;
}

/** Tablets added by a usual fill: boxes x box size, or null without a box size. */
export function usualFill(s: Supply): number | null {
  return s.box_size ? s.box_size * (s.boxes_per_fill ?? 1) : null;
}

/** Round to one decimal for display ("—" for none). */
export function fmtCount(n: number | null | undefined): string {
  return n == null ? '—' : String(Math.round(n * 10) / 10);
}

/** True when a medication's doses are counted directly in tablets/capsules/pills. */
export function dosedInTablets(med: any): boolean {
  return /^(tab|cap|pill)/i.test((med?.dose_unit ?? '').trim());
}

/** Supplies for a medication that have a tablet strength set, largest first. */
export function strengthSupplies(supplies: Supply[], med: any): Supply[] {
  if (dosedInTablets(med)) return [];
  return supplies
    .filter((s) => s.medication_id === med?.id && s.strength != null && s.strength > 0)
    .sort((a, b) => (b.strength ?? 0) - (a.strength ?? 0) || a.id - b.id);
}

/**
 * Default tablet counts per supply for `amount` (largest strength first, matching
 * `split_dose` in commands/medications.rs). Returns a map keyed by `supply.id`.
 */
export function defaultTabletSplit(amount: number | null | undefined, strengths: Supply[]): Record<number, number> {
  const out: Record<number, number> = {};
  for (const s of strengths) out[s.id] = 0;
  if (!strengths.length || amount == null || !(amount > 0)) return out;
  let rem = amount;
  for (const s of strengths) {
    const st = s.strength!;
    const n = Math.floor(rem / st + 1e-9);
    out[s.id] = n;
    rem -= n * st;
  }
  if (rem > 1e-6) {
    const smallest = strengths[strengths.length - 1];
    out[smallest.id] = Math.round((out[smallest.id] + rem / smallest.strength!) * 100) / 100;
  }
  return out;
}

/** Total dose amount resulting from a map of `supply.id -> tablet count`. */
export function tabletsTotalAmount(counts: Record<number, number>, strengths: Supply[]): number {
  let total = 0;
  for (const s of strengths) {
    const n = Number(counts[s.id] ?? 0);
    if (Number.isFinite(n) && n > 0 && s.strength) total += n * s.strength;
  }
  return Math.round(total * 1000) / 1000;
}

/** JSON string for `medication_doses.tablet_counts`, keeping only positive counts. */
export function serializeTabletCounts(counts: Record<number, number>): string | null {
  const clean: Record<string, number> = {};
  for (const [k, v] of Object.entries(counts)) {
    const n = Number(v);
    if (Number.isFinite(n) && n > 0) clean[k] = Math.round(n * 100) / 100;
  }
  return Object.keys(clean).length ? JSON.stringify(clean) : null;
}

/** Human-readable breakdown of a logged dose's explicit tablets, e.g. "1×8mg + 1×4mg". */
export function formatTabletBreakdown(
  tabletCountsJson: string | null | undefined,
  supplies: Supply[],
  med: any,
): string {
  if (!tabletCountsJson) return '';
  let parsed: Record<string, number>;
  try { parsed = JSON.parse(tabletCountsJson); } catch { return ''; }
  const unit = med?.dose_unit || 'mg';
  const mine = supplies
    .filter((s) => s.medication_id === med?.id)
    .sort((a, b) => (b.strength ?? 0) - (a.strength ?? 0) || a.id - b.id);
  const parts: string[] = [];
  for (const s of mine) {
    const n = Number(parsed[String(s.id)] ?? 0);
    if (!(n > 0)) continue;
    const label = s.strength != null ? `${s.strength}${unit}` : (s.label || 'tab');
    parts.push(`${fmtCount(n)}×${label}`);
  }
  return parts.join(' + ');
}

/**
 * When a med has only one tablet strength configured and the dose isn't a whole multiple
 * of it (e.g. 12 mg with only an 8 mg supply -> 1.5 × 8 mg), return a short description
 * so the UI can nudge the user to add the second strength in Supply & scripts.
 */
export function fractionalSingleHint(amount: number | null | undefined, strengths: Supply[], med: any): string | null {
  if (strengths.length !== 1 || amount == null || !(amount > 0)) return null;
  const st = strengths[0].strength!;
  const tabs = amount / st;
  if (Math.abs(tabs - Math.round(tabs)) < 1e-6) return null;
  const unit = med?.dose_unit || 'mg';
  return `${fmtCount(tabs)} × ${st}${unit}`;
}
