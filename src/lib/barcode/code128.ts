// Code128 bộ B thuần TS cho tem mã vạch (T16), khớp `barcoders` qua `fixtures.json` (RF6).

/**
 * Độ rộng vạch / khoảng (đen trước) của 107 ký hiệu Code128 theo giá trị 0–106; 106 là stop
 * (đã gồm vạch kết thúc 2 module).
 */
// prettier-ignore
const WIDTHS = [
  '212222', '222122', '222221', '121223', '121322', '131222', '122213', '122312', '132212',
  '221213', '221312', '231212', '112232', '122132', '122231', '113222', '123122', '123221',
  '223211', '221132', '221231', '213212', '223112', '312131', '311222', '321122', '321221',
  '312212', '322112', '322211', '212123', '212321', '232121', '111323', '131123', '131321',
  '112313', '132113', '132311', '211313', '231113', '231311', '112133', '112331', '132131',
  '113123', '113321', '133121', '313121', '211331', '231131', '213113', '213311', '213131',
  '311123', '311321', '331121', '312113', '312311', '332111', '314111', '221411', '431111',
  '111224', '111422', '121124', '121421', '141122', '141221', '112214', '112412', '122114',
  '122411', '142112', '142211', '241211', '221114', '413111', '241112', '134111', '111242',
  '121142', '121241', '114212', '124112', '124211', '411212', '421112', '421211', '212141',
  '214121', '412121', '111143', '111341', '131141', '114113', '114311', '411113', '411311',
  '113141', '114131', '311141', '411131', '211412', '211214', '211232', '2331112',
];

const START_B = 104;
const STOP = 106;

function push(out: boolean[], value: number) {
  let black = true;
  for (const w of WIDTHS[value]!) {
    for (let i = 0; i < Number(w); i++) out.push(black);
    black = !black;
  }
}

/** Mã hoá được bằng Code128 bộ B: chuỗi không rỗng, mọi ký tự ASCII in được (32–126). */
export function isCode128B(text: string): boolean {
  return text.length > 0 && /^[\x20-\x7e]+$/.test(text);
}

/**
 * Module Code128 bộ B (start B, dữ liệu, checksum mod 103, stop + vạch kết thúc):
 * `11 × (độ dài + 3) + 2` module. `null` nếu rỗng hoặc có ký tự ngoài ASCII 32–126.
 */
export function code128Modules(text: string): boolean[] | null {
  if (!isCode128B(text)) return null;
  const out: boolean[] = [];
  push(out, START_B);
  let sum = START_B;
  for (let i = 0; i < text.length; i++) {
    const v = text.charCodeAt(i) - 32;
    sum += v * (i + 1);
    push(out, v);
  }
  push(out, sum % 103);
  push(out, STOP);
  return out;
}
