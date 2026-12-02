// Biểu đồ thanh ngang (vd. top 10 hàng bán chạy), SVG tự vẽ (T12). Chỉ minh hoạ: nơi dùng luôn
// có bảng số đi kèm.

export interface HBarDatum {
  label: string;
  value: number;
}

const W = 640;
const ROW = 24;
const LABEL_W = 200;
const VALUE_W = 90;
/** Tên dài hơn từng này ký tự bị cắt (tooltip vẫn có tên đủ). */
const LABEL_CHARS = 30;

function r(n: number): number {
  return Math.round(n * 10) / 10;
}

export function HBarChart({
  data,
  format,
  ariaLabel,
}: {
  data: readonly HBarDatum[];
  /** `i` là chỉ số dòng (vd. số lượng mỗi hàng một đơn vị). */
  format: (n: number, i: number) => string;
  ariaLabel: string;
}) {
  const H = Math.max(1, data.length) * ROW + 4;
  const plotW = W - LABEL_W - VALUE_W;
  const max = Math.max(0, ...data.map((d) => d.value));
  const min = Math.min(0, ...data.map((d) => d.value));
  const span = max - min || 1;
  const x = (v: number) => LABEL_W + ((v - min) / span) * plotW;
  return (
    <svg
      role="img"
      aria-label={ariaLabel}
      viewBox={`0 0 ${W} ${H}`}
      width="100%"
      preserveAspectRatio="xMidYMid meet"
      className="block"
    >
      {data.map((d, i) => {
        const yMid = i * ROW + ROW / 2 + 2;
        const a = x(Math.min(0, d.value));
        const b = x(Math.max(0, d.value));
        const label =
          d.label.length > LABEL_CHARS ? `${d.label.slice(0, LABEL_CHARS - 1)}…` : d.label;
        return (
          <g key={i}>
            <text
              x={LABEL_W - 6}
              y={r(yMid)}
              dy="0.35em"
              textAnchor="end"
              fontSize={12}
              className="fill-slate-700"
            >
              {label}
            </text>
            <rect
              data-bar
              x={r(a)}
              y={r(yMid - ROW * 0.35)}
              width={r(Math.max(d.value === 0 ? 0 : 1, b - a))}
              height={r(ROW * 0.7)}
              className={d.value < 0 ? 'fill-red-500' : 'fill-blue-500'}
            >
              <title>{`${d.label}: ${format(d.value, i)}`}</title>
            </rect>
            <text
              x={r(Math.max(a, b) + 6)}
              y={r(yMid)}
              dy="0.35em"
              fontSize={12}
              className="fill-slate-600"
            >
              {format(d.value, i)}
            </text>
          </g>
        );
      })}
    </svg>
  );
}
