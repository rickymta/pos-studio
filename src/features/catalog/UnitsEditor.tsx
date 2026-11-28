import { Barcode, Plus, Printer, Trash2, X } from 'lucide-react';
import { Checkbox, RadioGroup } from 'radix-ui';
import { useState } from 'react';
import { MilliInput, MoneyInput } from '@/components/NumberInputs';
import { btnSecondary, inputCls, inputErrCls } from '@/components/styles';
import { vi } from '@/locales/vi';
import {
  describeFactor,
  newKey,
  normalizeBarcode,
  removeUnit,
  setDefault,
  setFor,
} from './unitsModel';
import type { UnitDraft, UnitKind } from './unitsModel';

const t = vi.catalog.units;

export interface DuplicateBarcodeInfo {
  barcode: string;
  product_id: string;
  product_name: string;
}

interface UnitsEditorProps {
  units: UnitDraft[];
  baseUnit: string;
  onChange: (units: UnitDraft[]) => void;
  /** Khoá `units` (chung) hoặc `<key>.<trường>`. */
  errors: Record<string, string>;
  duplicate: DuplicateBarcodeInfo | null;
  onOpenProduct: (id: string) => void;
  canViewCost: boolean;
  /** R21: sản phẩm đã có và người dùng thiếu `product.edit_price`. */
  restricted: boolean;
  /** Ô mã vạch nào đang được focus (để máy quét nhập vào đúng đơn vị). */
  onBarcodeFocus: (key: string | null) => void;
  /**
   * Cấp mã vạch nội bộ cho đơn vị chưa có mã (M6). Vắng = ẩn nút "Tạo mã nội bộ" (thiếu
   * `product.edit`, hoặc hàng cân — dùng tem của cân).
   */
  onGenerateBarcode?: (key: string) => void;
  /** Key của đơn vị đang chờ cấp mã nội bộ. */
  generatingKey?: string | null;
  /**
   * Mở trang In tem cho một đơn vị đã lưu (M6). Vắng = ẩn liên kết "In tem" (hàng cân, hàng
   * chưa lưu). Là liên kết nên vẫn bấm được khi bảng bị khoá vì thiếu `product.edit`.
   */
  onPrintLabel?: (unitId: string) => void;
}

const cell = 'px-2 py-2 align-top';
const head = 'px-2 py-2 text-left font-medium text-slate-600';

function BarcodeChips({
  unit,
  invalid,
  onChange,
  onFocusChange,
}: {
  unit: UnitDraft;
  invalid: boolean;
  onChange: (codes: string[]) => void;
  onFocusChange: (focused: boolean) => void;
}) {
  const [text, setText] = useState('');

  function commit() {
    const code = normalizeBarcode(text);
    setText('');
    if (code === '' || unit.barcodes.includes(code)) return;
    onChange([...unit.barcodes, code]);
  }

  return (
    <div
      className={`flex flex-wrap items-center gap-1 rounded border bg-white px-1.5 py-1 ${
        invalid ? 'border-red-500' : 'border-slate-300'
      }`}
    >
      {unit.barcodes.map((code) => (
        <span
          key={code}
          className="inline-flex items-center gap-1 rounded bg-slate-100 py-0.5 pr-1 pl-2 font-mono text-xs"
        >
          {code}
          <button
            type="button"
            aria-label={t.removeBarcode(code)}
            onClick={() => onChange(unit.barcodes.filter((c) => c !== code))}
            className="rounded p-0.5 text-slate-500 hover:bg-slate-200"
          >
            <X size={12} />
          </button>
        </span>
      ))}
      <input
        aria-label={t.barcodes}
        placeholder={unit.barcodes.length === 0 ? t.barcodeInput : ''}
        value={text}
        onChange={(e) => setText(e.target.value)}
        onFocus={() => onFocusChange(true)}
        onBlur={() => {
          onFocusChange(false);
          commit();
        }}
        onKeyDown={(e) => {
          // Máy quét: hook đã chặn Enter và tự thêm mã, đừng thêm lần nữa.
          if (e.key === 'Enter' && !e.defaultPrevented) {
            e.preventDefault();
            commit();
          } else if (e.key === 'Backspace' && text === '' && unit.barcodes.length > 0) {
            onChange(unit.barcodes.slice(0, -1));
          }
        }}
        className="min-w-24 flex-1 bg-transparent px-1 py-0.5 outline-none"
      />
    </div>
  );
}

function sameBarcode(a: string, b: string): boolean {
  return a === b || `0${a}` === b || a === `0${b}`;
}

export function UnitsEditor({
  units,
  baseUnit,
  onChange,
  errors,
  duplicate,
  onOpenProduct,
  canViewCost,
  restricted,
  onBarcodeFocus,
  onGenerateBarcode,
  generatingKey = null,
  onPrintLabel,
}: UnitsEditorProps) {
  const patch = (key: string, p: Partial<UnitDraft>) =>
    onChange(units.map((u) => (u.key === key ? { ...u, ...p } : u)));

  function addUnit() {
    onChange([
      ...units,
      {
        key: newKey(),
        name: '',
        factor_milli: 0,
        sale_price: 0,
        for_sale: !restricted,
        for_purchase: true,
        is_default_sale: false,
        is_default_purchase: false,
        barcodes: [],
      },
    ]);
  }

  const messages = [
    ...new Set(
      Object.entries(errors)
        .filter(([k]) => k === 'units' || (k.includes('.') && !k.endsWith('.barcodes')))
        .map(([, m]) => m),
    ),
  ];

  function radio(u: UnitDraft, kind: UnitKind) {
    const isSale = kind === 'sale';
    const checked = isSale ? u.is_default_sale : u.is_default_purchase;
    const allowed = isSale ? u.for_sale : u.for_purchase;
    return (
      <RadioGroup.Root
        value={checked ? u.key : ''}
        onValueChange={() => onChange(setDefault(units, u.key, kind))}
        disabled={!allowed || (isSale && restricted)}
      >
        <RadioGroup.Item
          value={u.key}
          aria-label={isSale ? t.defaultSale : t.defaultPurchase}
          className="flex h-4 w-4 items-center justify-center rounded-full border border-slate-400 bg-white data-[disabled]:opacity-40 data-[state=checked]:border-blue-600"
        >
          <RadioGroup.Indicator className="h-2 w-2 rounded-full bg-blue-600" />
        </RadioGroup.Item>
      </RadioGroup.Root>
    );
  }

  function check(u: UnitDraft, kind: UnitKind) {
    const isSale = kind === 'sale';
    return (
      <Checkbox.Root
        checked={isSale ? u.for_sale : u.for_purchase}
        disabled={isSale && restricted}
        title={isSale && restricted ? t.priceLocked : undefined}
        aria-label={isSale ? t.forSale : t.forPurchase}
        onCheckedChange={(v) => onChange(setFor(units, u.key, kind, v === true))}
        className="flex h-4 w-4 items-center justify-center rounded border border-slate-400 bg-white data-[disabled]:opacity-40 data-[state=checked]:border-blue-600 data-[state=checked]:bg-blue-600"
      >
        <Checkbox.Indicator className="text-xs leading-none text-white">✓</Checkbox.Indicator>
      </Checkbox.Root>
    );
  }

  return (
    <div className="space-y-3">
      <div className="overflow-x-auto">
        <table className="w-full min-w-[60rem] border-collapse text-sm">
          <thead>
            <tr className="border-b border-slate-200">
              <th className={`${head} w-28`}>{t.name}</th>
              <th className={`${head} w-32`}>{t.factor}</th>
              <th className={`${head} w-32`}>{t.salePrice}</th>
              {canViewCost && <th className={`${head} w-32`}>{t.lastPurchase}</th>}
              <th className={`${head} w-12 text-center`}>{t.forSale}</th>
              <th className={`${head} w-12 text-center`}>{t.forPurchase}</th>
              <th className={`${head} w-16 text-center`}>{t.defaultSale}</th>
              <th className={`${head} w-16 text-center`}>{t.defaultPurchase}</th>
              <th className={head}>{t.barcodes}</th>
              <th className="w-9" />
            </tr>
          </thead>
          <tbody>
            {units.map((u) => {
              const isBase = u.factor_milli === 1000;
              const lockedPrice = restricted && u.id !== undefined;
              const dup =
                duplicate &&
                u.barcodes.some((b) => sameBarcode(normalizeBarcode(b), duplicate.barcode));
              return (
                <tr key={u.key} className="border-b border-slate-100">
                  <td className={cell}>
                    <input
                      aria-label={t.name}
                      value={u.name}
                      disabled={isBase}
                      onChange={(e) => patch(u.key, { name: e.target.value })}
                      className={`${inputCls} ${errors[`${u.key}.name`] ? inputErrCls : ''}`}
                    />
                    {isBase && <span className="text-xs text-slate-400">{t.baseLabel}</span>}
                  </td>
                  <td className={cell}>
                    <MilliInput
                      aria-label={t.factor}
                      value={u.factor_milli}
                      disabled={isBase || (lockedPrice && u.for_sale)}
                      invalid={!!errors[`${u.key}.factor_milli`]}
                      onChange={(n) => patch(u.key, { factor_milli: n })}
                    />
                    <span className="block text-right text-xs text-slate-500">
                      {u.factor_milli > 0 ? describeFactor(u.factor_milli, baseUnit) : ''}
                    </span>
                  </td>
                  <td className={cell}>
                    <MoneyInput
                      aria-label={t.salePrice}
                      title={lockedPrice ? t.priceLocked : undefined}
                      value={u.sale_price}
                      disabled={lockedPrice}
                      invalid={!!errors[`${u.key}.sale_price`]}
                      onChange={(n) => patch(u.key, { sale_price: n })}
                    />
                  </td>
                  {canViewCost && (
                    <td className={cell}>
                      <MoneyInput
                        aria-label={t.lastPurchase}
                        value={u.last_purchase_price ?? 0}
                        invalid={!!errors[`${u.key}.last_purchase_price`]}
                        onChange={(n) => patch(u.key, { last_purchase_price: n })}
                      />
                    </td>
                  )}
                  <td className={`${cell} text-center`}>
                    <div className="flex justify-center">{check(u, 'sale')}</div>
                  </td>
                  <td className={`${cell} text-center`}>
                    <div className="flex justify-center">{check(u, 'purchase')}</div>
                  </td>
                  <td className={`${cell} text-center`}>
                    <div className="flex justify-center">{radio(u, 'sale')}</div>
                  </td>
                  <td className={`${cell} text-center`}>
                    <div className="flex justify-center">{radio(u, 'purchase')}</div>
                  </td>
                  <td className={cell}>
                    <BarcodeChips
                      unit={u}
                      invalid={!!errors[`${u.key}.barcodes`] || !!dup}
                      onChange={(codes) => patch(u.key, { barcodes: codes })}
                      onFocusChange={(f) => onBarcodeFocus(f ? u.key : null)}
                    />
                    {onGenerateBarcode && u.barcodes.length === 0 && (
                      <button
                        type="button"
                        title={t.generateInternalHint}
                        disabled={generatingKey !== null}
                        onClick={() => onGenerateBarcode(u.key)}
                        className="mt-1 inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-xs text-blue-700 hover:bg-blue-50 disabled:opacity-40"
                      >
                        <Barcode size={12} />
                        {t.generateInternal}
                      </button>
                    )}
                    {onPrintLabel && u.id && (
                      <a
                        href={`#/labels?unit=${encodeURIComponent(u.id)}`}
                        title={vi.labels.printUnitLabel}
                        onClick={(e) => {
                          e.preventDefault();
                          onPrintLabel(u.id!);
                        }}
                        className="mt-1 ml-1 inline-flex items-center gap-1 rounded px-1.5 py-0.5 text-xs text-blue-700 hover:bg-blue-50"
                      >
                        <Printer size={12} />
                        {vi.labels.printLabels}
                      </a>
                    )}
                    {errors[`${u.key}.barcodes`] && (
                      <p role="alert" className="mt-1 text-red-600">
                        {errors[`${u.key}.barcodes`]}
                      </p>
                    )}
                    {dup && duplicate && (
                      <p role="alert" className="mt-1 text-red-600">
                        {t.duplicateBarcode(duplicate.product_name)}{' '}
                        <button
                          type="button"
                          onClick={() => onOpenProduct(duplicate.product_id)}
                          className="underline hover:text-red-800"
                        >
                          {t.openProduct}
                        </button>
                      </p>
                    )}
                  </td>
                  <td className={cell}>
                    <button
                      type="button"
                      aria-label={t.remove}
                      title={t.remove}
                      disabled={isBase || (restricted && u.id !== undefined && u.for_sale)}
                      onClick={() => onChange(removeUnit(units, u.key))}
                      className="rounded p-1.5 text-slate-500 hover:bg-slate-100 disabled:opacity-30"
                    >
                      <Trash2 size={14} />
                    </button>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {messages.map((m) => (
        <p key={m} role="alert" className="text-red-600">
          {m}
        </p>
      ))}
      <button
        type="button"
        onClick={addUnit}
        className={`${btnSecondary} inline-flex items-center gap-1`}
      >
        <Plus size={14} />
        {t.add}
      </button>
    </div>
  );
}
