// Per-category activity load for a day: duration × category energy weight ×
// exertion factor (0 for Sleep / no-load; 1–5 exertion scale otherwise). A category's
// `load_group` says which bucket it feeds ('physical' | 'cognitive' | 'sensory');
// it is stored per category and edited on the Activity page. Kept in step with
// `load_expr()` / `BUCKET_EXPR` in pacing.rs.
const EXERTION_FACTORS = [0, 0.5, 0.7, 1.0, 1.5, 2.0];
export function exertionFactor(value: unknown): number {
  const n = Number(value);
  return Number.isFinite(n) ? EXERTION_FACTORS[Math.min(5, Math.max(0, Math.round(n)))] : EXERTION_FACTORS[3];
}

function legacyExertion(value: unknown): number {
  const cost = String(value ?? 'Medium').toLowerCase();
  return cost === 'low' ? 2 : cost === 'high' ? 5 : 3;
}

export interface DayLoad {
  phys: number;
  cog: number;
  sens: number;
  total: number;
}

export function computeDayLoad(entries: any[], activityTypes: any[], categories: any[]): DayLoad {
  let phys = 0, cog = 0, sens = 0;
  for (const entry of entries) {
    const type = activityTypes.find((t: any) => t.id === entry.activity_type_id);
    if (!type) continue;
    const cat = categories.find((c: any) => c.id === type.category_id);
    if (!cat) continue;
    // Sleep is off the 1-5 scale and always adds 0 load.
    const isSleep = String(type.name ?? '').trim().toLowerCase() === 'sleep';
    // Older rows predating the exertion migration fall back to the stored low/medium/high cost.
    const exertion = isSleep
      ? 0
      : Number(entry.exertion ?? type.default_exertion ?? legacyExertion(entry.energy_cost ?? type.default_energy_cost));
    const v = entry.duration_hours * (cat.energy_weight ?? 1) * exertionFactor(exertion);
    if (cat.load_group === 'physical') phys += v;
    else if (cat.load_group === 'cognitive') cog += v;
    else sens += v;
  }
  return { phys, cog, sens, total: phys + cog + sens };
}
