import type { components } from '@/lib/api/schema';

export type SalesSettings = components['schemas']['SalesSettingsDto'];
export type ScaleSettings = components['schemas']['ScaleSettingsDto'];
export type ScaleValueKind = components['schemas']['ScaleValueKindDto'];

/** Ô nhập của form Cài đặt bán hàng (dạng chuỗi như người dùng gõ). */
export interface SalesForm {
  allowBeyondStock: boolean;
  scaleEnabled: boolean;
  prefixes: string;
  internalPrefix: string;
  pluLen: string;
  valueKind: ScaleValueKind;
  decimals: string;
  bankBin: string;
  accountNo: string;
  accountName: string;
  footer: string;
  showBarcode: boolean;
  showTransferQr: boolean;
  showLogo: boolean;
}

/** Field lỗi theo tên field của máy chính (`scale.plu_len`, `vietqr.bank_bin`, …). */
export type SalesErrors = Partial<Record<string, string>>;

export function formFromSettings(s: SalesSettings): SalesForm {
  return {
    allowBeyondStock: s.allow_sell_beyond_stock,
    scaleEnabled: s.scale.enabled,
    prefixes: s.scale.prefixes.join(', '),
    internalPrefix: s.internal_prefix,
    pluLen: String(s.scale.plu_len),
    valueKind: s.scale.value_kind,
    decimals: String(s.scale.value_decimals),
    bankBin: s.vietqr?.bank_bin ?? '',
    accountNo: s.vietqr?.account_no ?? '',
    accountName: s.vietqr?.account_name ?? '',
    footer: s.receipt.footer,
    showBarcode: s.receipt.show_barcode,
    showTransferQr: s.receipt.show_transfer_qr,
    showLogo: s.receipt.show_logo,
  };
}

export function splitPrefixes(text: string): string[] {
  return text
    .split(/[,\s;]+/)
    .map((p) => p.trim())
    .filter((p) => p !== '');
}

function intIn(text: string, lo: number, hi: number): number | null {
  const s = text.trim();
  if (!/^\d+$/.test(s)) return null;
  const n = Number(s);
  return n >= lo && n <= hi ? n : null;
}

/** Bỏ dấu tiếng Việt và in hoa: `Nguyễn Văn Đức` → `NGUYEN VAN DUC`. */
export function toAccountName(text: string): string {
  return text.normalize('NFD').replace(/[̀-ͯ]/g, '').replace(/[đĐ]/g, 'D').toUpperCase();
}

/** Phần cài đặt mã cân đọc từ form, hoặc `null` khi có ô sai (dùng cho ô thử đọc mã). */
export function scaleFromForm(f: SalesForm): ScaleSettings | null {
  const pluLen = intIn(f.pluLen, 4, 6);
  const decimals = intIn(f.decimals, 0, 3);
  if (pluLen === null || decimals === null) return null;
  return {
    enabled: f.scaleEnabled,
    prefixes: splitPrefixes(f.prefixes),
    plu_len: pluLen,
    value_kind: f.valueKind,
    value_decimals: decimals,
  };
}

/** Kiểm tra form giống máy chính; không lỗi thì trả DTO để `PUT /settings/sales`. */
export function validateSales(
  f: SalesForm,
  t: {
    prefixes: string;
    prefixesEmpty: string;
    internalPrefix: string;
    internalOverlap: (prefix: string) => string;
    pluLen: string;
    decimals: string;
    bin: string;
    accountNo: string;
    accountName: string;
    footer: string;
  },
): { errors: SalesErrors; dto: SalesSettings | null } {
  const errors: SalesErrors = {};
  const prefixes = splitPrefixes(f.prefixes);
  if (prefixes.some((p) => !/^2\d$/.test(p)) || new Set(prefixes).size !== prefixes.length)
    errors['scale.prefixes'] = t.prefixes;
  else if (f.scaleEnabled && prefixes.length === 0) errors['scale.prefixes'] = t.prefixesEmpty;
  // Tiền tố mã nội bộ rời mọi tiền tố mã cân, kể cả khi mã cân đang tắt (như máy chính).
  const internalPrefix = f.internalPrefix.trim();
  if (!/^2\d$/.test(internalPrefix)) errors['internal_prefix'] = t.internalPrefix;
  else if (!errors['scale.prefixes'] && prefixes.includes(internalPrefix))
    errors['scale.prefixes'] = t.internalOverlap(internalPrefix);
  const pluLen = intIn(f.pluLen, 4, 6);
  if (pluLen === null) errors['scale.plu_len'] = t.pluLen;
  const decimals = intIn(f.decimals, 0, 3);
  if (decimals === null) errors['scale.value_decimals'] = t.decimals;

  const bin = f.bankBin.trim();
  const accountNo = f.accountNo.trim().toUpperCase();
  const accountName = toAccountName(f.accountName).split(/\s+/).filter(Boolean).join(' ');
  const hasQr = bin !== '' || accountNo !== '' || accountName !== '';
  if (hasQr) {
    if (!/^\d{6}$/.test(bin)) errors['vietqr.bank_bin'] = t.bin;
    if (!/^[0-9A-Z]{1,19}$/.test(accountNo)) errors['vietqr.account_no'] = t.accountNo;
    if (!/^[0-9A-Z ]{1,50}$/.test(accountName)) errors['vietqr.account_name'] = t.accountName;
  }
  const footer = f.footer.trim();
  if ([...footer].length > 200) errors['receipt.footer'] = t.footer;

  if (Object.keys(errors).length > 0 || pluLen === null || decimals === null)
    return { errors, dto: null };
  return {
    errors,
    dto: {
      allow_sell_beyond_stock: f.allowBeyondStock,
      scale: {
        enabled: f.scaleEnabled,
        prefixes,
        plu_len: pluLen,
        value_kind: f.valueKind,
        value_decimals: decimals,
      },
      internal_prefix: internalPrefix,
      vietqr: hasQr ? { bank_bin: bin, account_no: accountNo, account_name: accountName } : null,
      receipt: {
        footer,
        show_barcode: f.showBarcode,
        show_transfer_qr: f.showTransferQr,
        show_logo: f.showLogo,
      },
    },
  };
}

/** Số kiểm tra EAN-13 của 12 chữ số đầu. */
export function ean13CheckDigit(first12: string): number | null {
  if (!/^\d{12}$/.test(first12)) return null;
  let sum = 0;
  for (let i = 0; i < 12; i++) {
    const d = Number(first12[i]);
    sum += i % 2 === 0 ? d : d * 3;
  }
  return (10 - (sum % 10)) % 10;
}

export type ScalePreview =
  | { kind: 'not_scale' }
  | { kind: 'bad_check' }
  | { kind: 'weight'; plu: string; qtyMilli: number }
  | { kind: 'price'; plu: string; amount: number };

/** Đọc thử mã cân theo cài đặt (giống `sales::scale::parse_scale` ở máy chính). */
export function parseScale(code: string, s: ScaleSettings): ScalePreview {
  const c = code.trim();
  if (!s.enabled || !/^\d{13}$/.test(c)) return { kind: 'not_scale' };
  if (!s.prefixes.some((p) => c.startsWith(p))) return { kind: 'not_scale' };
  if (ean13CheckDigit(c.slice(0, 12)) !== Number(c[12])) return { kind: 'bad_check' };
  const plu = c.slice(2, 2 + s.plu_len);
  const value = Number(c.slice(2 + s.plu_len, 12));
  if (s.value_kind === 'weight')
    return { kind: 'weight', plu, qtyMilli: value * 10 ** (3 - s.value_decimals) };
  // Làm tròn nửa ra xa số 0 như `costing::round_div` (giá trị luôn không âm).
  return { kind: 'price', plu, amount: Math.round(value / 10 ** s.value_decimals) };
}
