import { code128Modules } from './code128';
import { ean13Modules, ean8Modules, isValidGs1 } from './ean';

export type SymbolKind = 'ean13' | 'ean8' | 'code128';

export interface BarcodeSymbol {
  kind: SymbolKind;
  /** `true` = vạch đen, chưa gồm vùng lặng. */
  modules: boolean[];
  /** Vùng lặng trái / phải, tính bằng module. */
  quiet: [number, number];
  /** Chữ in dưới vạch (UPC-A in thành EAN-13 có `0` đầu). */
  text: string;
}

/**
 * Chọn ký hiệu cho một mã vạch (T16): EAN-13 hợp lệ → EAN-13 (vùng lặng 11 / 7); UPC-A 12 chữ
 * số hợp lệ → EAN-13 `'0' + code` (cùng vạch); EAN-8 hợp lệ → EAN-8 (7 / 7); còn lại Code128
 * bộ B (10 / 10). Không mã hoá được (rỗng, ký tự ngoài ASCII in được) → `null`.
 */
export function symbolFor(code: string): BarcodeSymbol | null {
  if (isValidGs1(code, 13)) {
    return { kind: 'ean13', modules: ean13Modules(code)!, quiet: [11, 7], text: code };
  }
  if (isValidGs1(code, 12)) {
    const text = `0${code}`;
    return { kind: 'ean13', modules: ean13Modules(text)!, quiet: [11, 7], text };
  }
  if (isValidGs1(code, 8)) {
    return { kind: 'ean8', modules: ean8Modules(code)!, quiet: [7, 7], text: code };
  }
  const modules = code128Modules(code);
  if (!modules) return null;
  return { kind: 'code128', modules, quiet: [10, 10], text: code };
}

/** Tổng số module kể cả vùng lặng. */
export function totalModules(s: BarcodeSymbol): number {
  return s.modules.length + s.quiet[0] + s.quiet[1];
}
