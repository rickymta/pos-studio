// EAN-13 / EAN-8 thuần TS cho tem mã vạch (T16). Kết quả khớp `barcoders` qua `fixtures.json`
// (test ở cả hai phía, RF6). Module: `true` = vạch đen.

/** Mã L (bộ lẻ) của chữ số 0–9; mã R là phần bù của L, mã G là R đảo ngược. */
const L = [
  '0001101',
  '0011001',
  '0010011',
  '0111101',
  '0100011',
  '0110001',
  '0101111',
  '0111011',
  '0110111',
  '0001011',
];
const R = L.map((c) => [...c].map((b) => (b === '1' ? '0' : '1')).join(''));
const G = R.map((c) => [...c].reverse().join(''));

/** Chữ số đầu của EAN-13 chọn bộ L / G cho 6 chữ số bên trái. */
const PARITY = [
  'LLLLLL',
  'LLGLGG',
  'LLGGLG',
  'LLGGGL',
  'LGLLGG',
  'LGGLLG',
  'LGGGLL',
  'LGLGLG',
  'LGLGGL',
  'LGGLGL',
];

const GUARD = '101';
const MIDDLE = '01010';

function bits(s: string): boolean[] {
  return [...s].map((c) => c === '1');
}

/**
 * Số kiểm tra GS1 cho các chữ số trước nó (EAN-13: 12, EAN-8: 7, UPC-A: 11): trọng số 3 cho
 * chữ số ở vị trí lẻ tính từ phải sang.
 */
export function gs1CheckDigit(body: string): number {
  let sum = 0;
  for (let i = 0; i < body.length; i++) {
    const fromRight = body.length - i;
    sum += Number(body[i]) * (fromRight % 2 === 1 ? 3 : 1);
  }
  return (10 - (sum % 10)) % 10;
}

/** Đúng `n` chữ số và số kiểm tra cuối đúng. */
export function isValidGs1(code: string, n: number): boolean {
  if (code.length !== n || !/^\d+$/.test(code)) return false;
  return gs1CheckDigit(code.slice(0, -1)) === Number(code[n - 1]);
}

/** 95 module của EAN-13; `null` nếu không đúng 13 chữ số hoặc sai số kiểm tra. */
export function ean13Modules(code: string): boolean[] | null {
  if (!isValidGs1(code, 13)) return null;
  const d = [...code].map(Number);
  const parity = PARITY[d[0]!]!;
  let out = GUARD;
  for (let i = 1; i <= 6; i++) out += (parity[i - 1] === 'L' ? L : G)[d[i]!]!;
  out += MIDDLE;
  for (let i = 7; i <= 12; i++) out += R[d[i]!]!;
  out += GUARD;
  return bits(out);
}

/** 67 module của EAN-8; `null` nếu không đúng 8 chữ số hoặc sai số kiểm tra. */
export function ean8Modules(code: string): boolean[] | null {
  if (!isValidGs1(code, 8)) return null;
  const d = [...code].map(Number);
  let out = GUARD;
  for (let i = 0; i < 4; i++) out += L[d[i]!]!;
  out += MIDDLE;
  for (let i = 4; i < 8; i++) out += R[d[i]!]!;
  out += GUARD;
  return bits(out);
}
