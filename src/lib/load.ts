// Activity load in four areas: physical, social, cognitive and sensory. Kept in step
// with `area_load_expr()` / `load_expr()` in commands/pacing.rs (and the slot load in
// activity_xlsx.rs).
//
//   load in an area = duration_hours × area-score factor × exertion factor
//   total           = physical + social + cognitive + sensory
//
// Both factors use the same 0–5 curve (0 = none, 1 = 0.5, 2 = 0.7, 3 = 1.0, 4 = 1.5,
// 5 = 2.0). Each category stores a 0–5 score per area. An entry with a secondary
// activity takes the higher of the two category scores per area (both happen in the
// same block of time, so the hour is not counted twice); an explicit per-occurrence
// `*_score` override replaces that for the one entry. NULL overrides follow the
// category scores.

export const EXERTION_FACTORS = [0, 0.5, 0.7, 1.0, 1.5, 2.0];

/// Exertion 0 (Sleep/no-load) → 0, 1–5 → 0.5…2.0.
export function exertionFactor(value: unknown): number {
  const n = Number(value);
  return Number.isFinite(n) ? EXERTION_FACTORS[Math.min(5, Math.max(0, Math.round(n)))] : EXERTION_FACTORS[3];
}

/// Same curve for a load-area score: 0 = none, 3 = normal (1.0), 5 = very high (2.0).
export function areaFactor(value: unknown): number {
  const n = Number(value);
  return Number.isFinite(n) ? EXERTION_FACTORS[Math.min(5, Math.max(0, Math.round(n)))] : EXERTION_FACTORS[3];
}

export const LOAD_AREAS = [
  { key: 'physical',  label: 'Physical',  short: 'Phys', color: 'var(--accent)' },
  { key: 'social',    label: 'Social',    short: 'Soc',  color: 'var(--sky)' },
  { key: 'cognitive', label: 'Cognitive', short: 'Cog',  color: 'var(--peri)' },
  { key: 'sensory',   label: 'Sensory',   short: 'Sens', color: 'var(--amber)' },
] as const;

export type LoadAreaKey = (typeof LOAD_AREAS)[number]['key'];
export const AREA_KEYS: LoadAreaKey[] = LOAD_AREAS.map((a) => a.key);
export type LoadMix = Record<LoadAreaKey, number>;

function clampScore(value: unknown): number {
  const n = Number(value);
  if (!Number.isFinite(n)) return 0;
  return Math.min(5, Math.max(0, Math.round(n)));
}

function legacyExertion(value: unknown): number {
  const cost = String(value ?? 'Medium').toLowerCase();
  return cost === 'low' ? 2 : cost === 'high' ? 5 : 3;
}

/// The four area scores for one activity (or a primary + secondary pair). Overrides,
/// when present, win per area; otherwise the higher of the two categories' scores.
export function areaScores(
  type: any | undefined,
  secondaryType: any | undefined,
  categories: any[],
  overrides?: Partial<LoadMix> | null,
): LoadMix {
  const zero: LoadMix = { physical: 0, social: 0, cognitive: 0, sensory: 0 };
  if (!type) return zero;
  const cat = categories.find((c: any) => c.id === type.category_id);
  const cat2 = secondaryType ? categories.find((c: any) => c.id === secondaryType.category_id) : null;
  const out = { ...zero };
  for (const key of AREA_KEYS) {
    const ov = overrides?.[key];
    if (ov != null) {
      out[key] = clampScore(ov);
    } else {
      const a = clampScore(cat?.[`${key}_score`] ?? 0);
      const b = clampScore(cat2?.[`${key}_score`] ?? 0);
      out[key] = Math.max(a, b);
    }
  }
  return out;
}

/// The area with the highest score (0 scores ignored), for a dot colour. Ties follow
/// the LOAD_AREAS order (physical, social, cognitive, sensory).
export function dominantArea(scores: LoadMix): LoadAreaKey | null {
  let best: LoadAreaKey | null = null;
  for (const key of AREA_KEYS) {
    if (scores[key] > 0 && (best === null || scores[key] > scores[best])) best = key;
  }
  return best;
}

export interface DayLoad {
  physical: number;
  social: number;
  cognitive: number;
  sensory: number;
  total: number;
}

export function computeDayLoad(entries: any[], activityTypes: any[], categories: any[]): DayLoad {
  let physical = 0, social = 0, cognitive = 0, sensory = 0;
  for (const entry of entries) {
    const type = activityTypes.find((t: any) => t.id === entry.activity_type_id);
    if (!type) continue;
    const secondary = entry.secondary_type_id != null
      ? activityTypes.find((t: any) => t.id === entry.secondary_type_id)
      : undefined;
    // Sleep is off the 1-5 scale and always adds 0 load.
    const isSleep = String(type.name ?? '').trim().toLowerCase() === 'sleep';
    // Older rows predating the exertion migration fall back to the stored low/medium/high cost.
    const exertion = isSleep
      ? 0
      : Number(entry.exertion ?? type.default_exertion ?? legacyExertion(entry.energy_cost ?? type.default_energy_cost));
    const ef = exertionFactor(exertion);
    const overrides: Partial<LoadMix> = {};
    for (const key of AREA_KEYS) {
      const v = entry[`${key}_score`];
      if (v != null) overrides[key] = Number(v);
    }
    const scores = areaScores(type, secondary, categories, overrides);
    const hours = Number(entry.duration_hours) || 0;
    physical += hours * ef * areaFactor(scores.physical);
    social += hours * ef * areaFactor(scores.social);
    cognitive += hours * ef * areaFactor(scores.cognitive);
    sensory += hours * ef * areaFactor(scores.sensory);
  }
  return { physical, social, cognitive, sensory, total: physical + social + cognitive + sensory };
}
