import { main } from "./models";

export type GaugeTone =
  | "accent"
  | "hp"
  | "atk"
  | "def"
  | "spd"
  | "soul"
  | "heart"
  | "work"
  | "tech"
  | "tier";

export const ELEMENT_META: Record<
  string,
  { label: string; glyph: string }
> = {
  normal: { label: "무", glyph: "○" },
  fire: { label: "화염", glyph: "▲" },
  water: { label: "물", glyph: "●" },
  leaf: { label: "풀", glyph: "♣" },
  electricity: { label: "번개", glyph: "⚡" },
  ice: { label: "얼음", glyph: "❄" },
  earth: { label: "땅", glyph: "◆" },
  dark: { label: "어둠", glyph: "☾" },
  dragon: { label: "용", glyph: "✦" },
};

export function elementKey(el?: string): string {
  const k = (el || "").toLowerCase();
  return k in ELEMENT_META ? k : "none";
}

/**
 * Matches a save speciesId (which may carry a BOSS_ prefix or _Otomo suffix)
 * against the static pal list keyed by lowercased PalChoice.id.
 */
export function lookupElements(
  byId: Record<string, string[]>,
  speciesId: string,
): string[] {
  const raw = (speciesId || "").toLowerCase();
  if (!raw) return [];
  const candidates = [raw];
  if (raw.startsWith("boss_")) candidates.push(raw.slice(5));
  for (const c of candidates) {
    if (byId[c]?.length) return byId[c];
    if (c.endsWith("_otomo")) {
      const trimmed = c.slice(0, -6);
      if (byId[trimmed]?.length) return byId[trimmed];
    }
  }
  return [];
}

/** Maps a passive rank to its CSS tier class and accessible non-color glyph. */
export function passiveTier(p: main.PassiveInfo): {
  cls: string;
  glyph: string;
} {
  if (!p.known || p.rank === 0) return { cls: "rank0", glyph: "?" };
  if (p.rank >= 4) return { cls: `rank${p.rank}`, glyph: "✦" };
  if (p.rank === 3) return { cls: "rank3", glyph: "▲▲" };
  if (p.rank > 0) return { cls: `rank${p.rank}`, glyph: "▲" };
  if (p.rank <= -3) return { cls: "rankneg rankneg3", glyph: "▼▼▼" };
  if (p.rank === -2) return { cls: "rankneg rankneg2", glyph: "▼▼" };
  return { cls: "rankneg", glyph: "▼" };
}

/**
 * Compact RPG stat/progress gauge. Visualizes a value against its cap while
 * leaving the surrounding input controls untouched.
 */
export function Gauge({
  value,
  max,
  tone = "accent",
  segments,
  label,
}: {
  value: number;
  max: number;
  tone?: GaugeTone;
  segments?: number;
  label?: string;
}) {
  const safeMax = max > 0 ? max : 1;
  const clamped = Math.max(0, Math.min(value, safeMax));
  const pct = Math.round((clamped / safeMax) * 100);

  let tierCls = "";
  if (tone === "tier") {
    if (pct >= 95) tierCls = "tier-max";
    else if (pct >= 70) tierCls = "tier-high";
    else if (pct >= 40) tierCls = "tier-mid";
    else tierCls = "tier-low";
  }

  return (
    <div
      className={`gauge tone-${tone} ${tierCls} ${segments ? "segmented" : ""}`}
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={safeMax}
      aria-valuenow={clamped}
    >
      <div className="gauge-fill" style={{ width: `${pct}%` }} />
      {segments && segments > 1 && (
        <div className="gauge-ticks" aria-hidden="true">
          {Array.from({ length: segments - 1 }, (_, i) => (
            <span key={i} />
          ))}
        </div>
      )}
    </div>
  );
}
