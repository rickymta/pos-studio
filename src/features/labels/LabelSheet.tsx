// Trang tem dạng SVG đơn vị mm (dùng chung cho Xem trước và bản in). Mỗi mã vạch là một
// `<path>` nên 1.000 tem vẫn nhẹ; `crispEdges` để vạch không bị làm mờ.
import type { ReactNode } from 'react';
import { symbolFor, totalModules } from '@/lib/barcode/symbol';
import { formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import { labelBox, labelOrigin, moduleMm, wrapName } from './labelLayout';
import type { LabelContent } from './labelLayout';
import type { LabelTemplate } from './templates';

const t = vi.labels;

/** Dữ liệu in một tem (một đơn vị tính). */
export interface LabelData {
  name: string;
  unit_name: string;
  sale_price: number;
  sku: string;
  barcode: string | null;
}

const FONT = 'Arial, "Segoe UI", sans-serif';
/** Lề hai bên dành cho vạch (vùng lặng được tính trong `moduleMm`). */
const BAR_EDGE_MM = 0.5;

function r(n: number): number {
  return Math.round(n * 1000) / 1000;
}

/** Đường vẽ các vạch đen: mỗi đoạn module đen liền nhau là một hình chữ nhật. */
function barsPath(modules: boolean[], x0: number, y: number, m: number, h: number): string {
  let d = '';
  let i = 0;
  while (i < modules.length) {
    if (!modules[i]) {
      i++;
      continue;
    }
    let j = i;
    while (j < modules.length && modules[j]) j++;
    const w = (j - i) * m;
    d += `M${r(x0 + i * m)} ${r(y)}h${r(w)}v${r(h)}h${r(-w)}z`;
    i = j;
  }
  return d;
}

function Label({
  data,
  tpl,
  content,
  storeName,
}: {
  data: LabelData;
  tpl: LabelTemplate;
  content: LabelContent;
  storeName: string;
}) {
  const w = tpl.label.width_mm;
  const h = tpl.label.height_mm;
  const b = labelBox(h);
  const inner = w - 2 * b.pad;
  const parts: ReactNode[] = [];
  let y = b.pad;

  if (content.store_name && storeName) {
    y += b.storeFont;
    parts.push(
      <text key="store" x={w / 2} y={r(y)} fontSize={r(b.storeFont)} textAnchor="middle">
        {wrapName(storeName, inner, b.storeFont, 1)[0]}
      </text>,
    );
    y += b.storeFont * 0.25;
  }
  if (content.name) {
    wrapName(data.name, inner, b.nameFont, 2).forEach((line, i) => {
      y += b.nameFont * 1.05;
      parts.push(
        <text key={`n${i}`} x={w / 2} y={r(y)} fontSize={r(b.nameFont)} textAnchor="middle">
          {line}
        </text>,
      );
    });
    y += b.nameFont * 0.2;
  }
  if (content.price) {
    y += b.priceFont;
    parts.push(
      <text
        key="price"
        x={w / 2}
        y={r(y)}
        fontSize={r(b.priceFont)}
        fontWeight="bold"
        textAnchor="middle"
        data-price
      >
        {formatVnd(data.sale_price)}
        {content.unit && (
          <tspan fontSize={r(b.priceFont * 0.6)} fontWeight="normal">
            {` / ${data.unit_name}`}
          </tspan>
        )}
      </text>,
    );
    y += b.priceFont * 0.25;
  }

  // Phần dưới: mã hàng (tuỳ chọn) ở đáy, số dưới vạch, rồi vạch chiếm chỗ còn lại.
  let bottom = h - b.pad;
  if (content.sku) {
    parts.push(
      <text key="sku" x={w / 2} y={r(bottom)} fontSize={r(b.skuFont)} textAnchor="middle">
        {data.sku}
      </text>,
    );
    bottom -= b.skuFont * 1.1;
  }

  if (data.barcode) {
    const sym = symbolFor(data.barcode);
    const m = sym ? moduleMm(totalModules(sym), w - 2 * BAR_EDGE_MM) : null;
    const barTop = y + 0.4;
    const barH = bottom - b.digitsFont * 1.05 - barTop;
    if (!sym || m === null || barH < 2) {
      parts.push(
        <text
          key="warn"
          x={w / 2}
          y={r((barTop + bottom) / 2)}
          fontSize={r(b.skuFont)}
          textAnchor="middle"
          data-warning
        >
          {!sym ? t.cannotEncode : t.tooNarrow}
        </text>,
      );
    } else {
      const x0 = (w - totalModules(sym) * m) / 2 + sym.quiet[0] * m;
      parts.push(
        <path key="bars" d={barsPath(sym.modules, x0, barTop, m, barH)} fill="#000" data-bars />,
        <text
          key="digits"
          x={w / 2}
          y={r(bottom)}
          fontSize={r(b.digitsFont)}
          textAnchor="middle"
          letterSpacing={sym.kind === 'code128' ? 0 : r(b.digitsFont * 0.12)}
        >
          {sym.text}
        </text>,
      );
    }
  }
  return <>{parts}</>;
}

/** Các trang tem; `scale` chỉ để xem trước trên màn hình (bản in luôn 1). */
export function LabelSheet({
  pages,
  tpl,
  content,
  storeName,
  scale = 1,
  outline = false,
}: {
  pages: LabelData[][];
  tpl: LabelTemplate;
  content: LabelContent;
  storeName: string;
  scale?: number;
  /** Viền mờ quanh từng tem (chỉ khi xem trước). */
  outline?: boolean;
}) {
  const W = tpl.page.width_mm;
  const H = tpl.page.height_mm;
  return (
    <>
      {pages.map((page, pi) => (
        <div key={pi} className="print-page" data-page>
          <svg
            xmlns="http://www.w3.org/2000/svg"
            width={`${r(W * scale)}mm`}
            height={`${r(H * scale)}mm`}
            viewBox={`0 0 ${W} ${H}`}
            shapeRendering="crispEdges"
            fontFamily={FONT}
            fill="#000"
            style={{ display: 'block', background: '#fff' }}
          >
            {page.map((data, i) => {
              const o = labelOrigin(tpl, i);
              return (
                <g key={i} transform={`translate(${r(o.x)} ${r(o.y)})`} data-label>
                  {outline && (
                    <rect
                      width={tpl.label.width_mm}
                      height={tpl.label.height_mm}
                      fill="none"
                      stroke="#cbd5e1"
                      strokeWidth={0.2}
                      strokeDasharray="1 1"
                    />
                  )}
                  <Label data={data} tpl={tpl} content={content} storeName={storeName} />
                </g>
              );
            })}
          </svg>
        </div>
      ))}
    </>
  );
}
