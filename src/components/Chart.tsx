// Hand-rolled SVG line chart — no charting dependency (PRD §8 durability). Renders
// a single time-series in the app's dark palette using CSS variables, with a few
// y gridlines and first/last x labels. Deliberately small; the dashboard needs
// only simple progression lines (PRD §6.7).
import type { SeriesPoint } from "../api/types";
import { Empty } from "./ui";

interface LineChartProps {
  points: SeriesPoint[];
  color?: string;
  /** Format a y value for the axis labels and point titles. */
  format?: (n: number) => string;
  /** Anchor the y-axis at zero rather than the series minimum. */
  yZero?: boolean;
  height?: number;
}

const W = 640;
const PAD = { l: 46, r: 14, t: 14, b: 26 };

function shortDate(iso: string): string {
  // Accepts "YYYY-MM-DD" (or a longer ISO); show "MMM D".
  const d = new Date(`${iso.slice(0, 10)}T00:00:00`);
  if (Number.isNaN(d.getTime())) return iso;
  return d.toLocaleDateString(undefined, { month: "short", day: "numeric" });
}

export function LineChart({
  points,
  color = "var(--accent)",
  format = (n) => `${Math.round(n)}`,
  yZero = false,
  height = 180,
}: LineChartProps) {
  if (points.length === 0) return <Empty>No data yet.</Empty>;

  const H = height;
  const plotW = W - PAD.l - PAD.r;
  const plotH = H - PAD.t - PAD.b;

  const values = points.map((p) => p.value);
  let yMin = yZero ? 0 : Math.min(...values);
  let yMax = Math.max(...values);
  if (yMax === yMin) yMax = yMin + 1;
  // a touch of headroom
  yMax += (yMax - yMin) * 0.08;

  const n = points.length;
  const x = (i: number) => PAD.l + (n === 1 ? plotW / 2 : (i / (n - 1)) * plotW);
  const y = (v: number) => PAD.t + plotH - ((v - yMin) / (yMax - yMin)) * plotH;

  const line = points.map((p, i) => `${i === 0 ? "M" : "L"}${x(i).toFixed(1)},${y(p.value).toFixed(1)}`).join(" ");
  const area = `${line} L${x(n - 1).toFixed(1)},${(PAD.t + plotH).toFixed(1)} L${x(0).toFixed(1)},${(
    PAD.t + plotH
  ).toFixed(1)} Z`;

  const gridVals = [yMin, (yMin + yMax) / 2, yMax];

  return (
    <svg viewBox={`0 0 ${W} ${H}`} width="100%" height={H} role="img" preserveAspectRatio="xMidYMid meet">
      {gridVals.map((gv, i) => (
        <g key={i}>
          <line
            x1={PAD.l}
            x2={W - PAD.r}
            y1={y(gv)}
            y2={y(gv)}
            stroke="var(--line)"
            strokeWidth={1}
          />
          <text x={PAD.l - 8} y={y(gv) + 4} textAnchor="end" fontSize={11} fill="var(--text-faint)">
            {format(gv)}
          </text>
        </g>
      ))}

      <path d={area} fill={color} opacity={0.12} />
      <path d={line} fill="none" stroke={color} strokeWidth={2} strokeLinejoin="round" strokeLinecap="round" />

      {points.map((p, i) => (
        <circle key={i} cx={x(i)} cy={y(p.value)} r={n > 40 ? 0 : 2.5} fill={color}>
          <title>{`${shortDate(p.date)}: ${format(p.value)}`}</title>
        </circle>
      ))}

      <text x={PAD.l} y={H - 8} fontSize={11} fill="var(--text-faint)">
        {shortDate(points[0].date)}
      </text>
      {n > 1 && (
        <text x={W - PAD.r} y={H - 8} textAnchor="end" fontSize={11} fill="var(--text-faint)">
          {shortDate(points[n - 1].date)}
        </text>
      )}
    </svg>
  );
}
