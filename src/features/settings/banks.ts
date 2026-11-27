/** Ngân hàng hay dùng cho VietQR: tên ngắn và mã BIN (NAPAS). Ngân hàng khác thì nhập BIN tay. */
export interface Bank {
  name: string;
  bin: string;
}

export const BANKS: readonly Bank[] = [
  { name: 'Vietcombank', bin: '970436' },
  { name: 'VietinBank', bin: '970415' },
  { name: 'BIDV', bin: '970418' },
  { name: 'Agribank', bin: '970405' },
  { name: 'Techcombank', bin: '970407' },
  { name: 'MB', bin: '970422' },
  { name: 'ACB', bin: '970416' },
  { name: 'VPBank', bin: '970432' },
  { name: 'TPBank', bin: '970423' },
  { name: 'Sacombank', bin: '970403' },
];

export function bankByBin(bin: string): Bank | undefined {
  return BANKS.find((b) => b.bin === bin.trim());
}
