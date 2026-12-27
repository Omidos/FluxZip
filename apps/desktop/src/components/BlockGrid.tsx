interface BlockGridProps {
  percent: number;
  active?: boolean;
  labelPending: string;
  labelActive: string;
  labelDone: string;
}

const TOTAL_CELLS = 64; // 16 x 4 crisp parallel block grid

/**
 * Interpolates a completed block color from deep teal (#0d9488) to warm amber/gold (#f59e0b),
 * echoing Zipflare's signature BlockGrid visual language.
 */
function cellColor(index: number): string {
  const t = index / (TOTAL_CELLS - 1);
  // Teal (13, 148, 136) -> Cyan-teal (20, 184, 166) -> Amber (245, 158, 11)
  if (t < 0.5) {
    const k = t * 2;
    const r = Math.round(13 + (45 - 13) * k);
    const g = Math.round(148 + (186 - 148) * k);
    const b = Math.round(136 + (160 - 136) * k);
    return `rgb(${r}, ${g}, ${b})`;
  }
  const k = (t - 0.5) * 2;
  const r = Math.round(45 + (245 - 45) * k);
  const g = Math.round(186 + (166 - 186) * k);
  const b = Math.round(160 + (26 - 160) * k);
  return `rgb(${r}, ${g}, ${b})`;
}

export function BlockGrid({
  percent,
  active = false,
  labelPending,
  labelActive,
  labelDone,
}: BlockGridProps) {
  const clamped = Math.max(0, Math.min(100, percent));
  const doneCount = Math.floor((clamped / 100) * TOTAL_CELLS);
  const activeStart = active && clamped < 100 ? doneCount : TOTAL_CELLS;
  const activeEnd = active && clamped < 100 ? Math.min(TOTAL_CELLS, doneCount + 3) : TOTAL_CELLS;

  return (
    <div className="blockgrid-wrap" aria-label={`${Math.round(clamped)}%`}>
      <div className="blockgrid" role="img" aria-hidden="true">
        {Array.from({ length: TOTAL_CELLS }, (_, idx) => {
          const isDone = idx < doneCount;
          const isActive = idx >= activeStart && idx < activeEnd;
          const cls = isDone
            ? "block-cell done"
            : isActive
              ? "block-cell active"
              : "block-cell pending";
          return (
            <div
              key={idx}
              className={cls}
              style={isDone ? { backgroundColor: cellColor(idx) } : undefined}
            />
          );
        })}
      </div>
      <div className="blockgrid-legend">
        <span className="legend-item">
          <span className="legend-swatch done" />
          {labelDone}
        </span>
        <span className="legend-item">
          <span className="legend-swatch active" />
          {labelActive}
        </span>
        <span className="legend-item">
          <span className="legend-swatch pending" />
          {labelPending}
        </span>
      </div>
    </div>
  );
}
