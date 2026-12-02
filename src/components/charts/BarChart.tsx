// Biểu đồ cột dọc theo kỳ, SVG tự vẽ (T12): cột `value` (âm vẽ dưới trục 0, màu đỏ), đường +
// chấm `value2` tuỳ chọn (vd. lợi nhuận). Chỉ minh hoạ: nơi dùng luôn có bảng số đi kèm.
import { niceTicks } from './ticks';

export interface BarDatum {
  label: string;
  value: number;
  value2?: number | null;
}

const W = 640;
const M = { top: 8, right: 8, bottom: 22, left: 60 };
/** Nhiều hơn từng này kỳ thì nhãn trục ngang chỉ hiện cách quãng. */
const MAX_X_LABELS = 15;

function r(n: number): number {
  return Math.round(n * 10) / 10;
}

export function BarChart({
  data,
  format,
  height = 220,
  ariaLabel,
  valueName,
  value2Name,
}: {
  data: readonly BarDatum[];
  format: (n: number) => string;
  height?: number;
  ariaLabel: string;
  /** Tên chuỗi trong tooltip, vd. "Doanh thu thuần". */
  valueName?: string;
  value2Name?: string;
}) {
  const H = height;
  const plotW = W - M.left - M.right;
  const plotH = H - M.top - M.bottom;
  const values = data.flatMap((d) => (d.value2 == null ? [d.value] : [d.value, d.value2]));
  const ticks = niceTicks(Math.min(0, ...values), Math.max(0, ...values));
  const lo = ticks[0]!;
  const hi = ticks[ticks.length - 1]!;
  const y = (v: number) => M.top + plotH - ((v - lo) / (hi - lo)) * plotH;
  const band = plotW / Math.max(1, data.length);
  const barW = Math.max(1, band * 0.7);
  const x = (i: number) => M.left + i * band + band / 2;
  const labelStep = data.length > MAX_X_LABELS ? Math.ceil(data.length / MAX_X_LABELS) : 1;
  const hasValue2 = data.some((d) => d.value2 != null);
  const tip = (name: string | undefined, v: number) => (name ? `${name}: ${format(v)}` : format(v));
  const line = data
    .map((d, i) => (d.value2 == null ? null : `${r(x(i))},${r(y(d.value2))}`))
    .filter((p): p is string => p !== null)
    .join(' ');

  return (
    <svg
      role="img"
      aria-label={ariaLabel}
      viewBox={`0 0 ${W} ${H}`}
      width="100%"
      preserveAspectRatio="xMidYMid meet"
      className="block text-slate-500"
    >
      <g data-axis="y">
        {ticks.map((tv) => (
          <g key={tv}>
            <line
              x1={M.left}
              x2={W - M.right}
              y1={r(y(tv))}
              y2={r(y(tv))}
              className={tv === 0 ? 'stroke-slate-400' : 'stroke-slate-200'}
              strokeWidth={1}
            />
            <text
              x={M.left - 6}
              y={r(y(tv))}
              dy="0.35em"
              textAnchor="end"
              fontSize={11}
              className="fill-slate-500"
            >
              {format(tv)}
            </text>
          </g>
        ))}
      </g>
      <g data-series="value">
        {data.map((d, i) => {
          const top = y(Math.max(0, d.value));
          const bottom = y(Math.min(0, d.value));
          return (
            <rect
              key={i}
              data-bar
              data-negative={d.value < 0 || undefined}
              x={r(x(i) - barW / 2)}
              y={r(top)}
              width={r(barW)}
              height={r(Math.max(d.value === 0 ? 0 : 1, bottom - top))}
              className={d.value < 0 ? 'fill-red-500' : 'fill-blue-500'}
            >
              <title>
                {`${d.label} — ${tip(valueName, d.value)}`}
                {d.value2 != null ? ` · ${tip(value2Name, d.value2)}` : ''}
              </title>
            </rect>
          );
        })}
      </g>
      {hasValue2 && (
        <g data-series="value2" className="fill-emerald-600 stroke-emerald-600">
          <polyline points={line} fill="none" strokeWidth={2} />
          {data.map((d, i) =>
            d.value2 == null ? null : (
              <circle key={i} cx={r(x(i))} cy={r(y(d.value2))} r={3}>
                <title>{`${d.label} — ${tip(value2Name, d.value2)}`}</title>
              </circle>
            ),
          )}
        </g>
      )}
      <g data-axis="x">
        {data.map((d, i) =>
          // Đếm từ kỳ cuối (hôm nay luôn có nhãn).
          (data.length - 1 - i) % labelStep === 0 ? (
            <text
              key={i}
              x={r(x(i))}
              y={H - 6}
              textAnchor="middle"
              fontSize={11}
              className="fill-slate-500"
            >
              {d.label}
            </text>
          ) : null,
        )}
      </g>
    </svg>
  );
}
