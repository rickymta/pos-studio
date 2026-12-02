import { Eye, FileText, Printer } from 'lucide-react';
import { useState } from 'react';
import { PrintPreviewDialog } from '@/components/print/PrintPreviewDialog';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { printErrorMessage } from '@/features/pos/printing';
import { useApi } from '@/lib/api/hooks';
import { canPrint, canPrintPage } from '@/lib/native';
import type { ShiftSummary } from '@/lib/native';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { ShiftCloseSheet } from './ShiftCloseSheet';
import { fetchShiftSummary, printShiftSheet, printShiftWithToast } from './shiftPrint';
import type { ShiftPrintMode } from './shiftPrint';

const t = vi.cash.print;

/**
 * Các nút in phiếu chốt ca: nhiệt (chỉ ứng dụng desktop), A4 (hộp thoại in) và xem trước A4.
 * `primary`: nút in nhiệt (hoặc A4 khi không in nhiệt được) là nút chính.
 */
export function ShiftPrintActions({
  shiftId,
  primary = false,
  thermalLabel = t.thermalShort,
}: {
  shiftId: string;
  primary?: boolean;
  thermalLabel?: string;
}) {
  const api = useApi();
  const [busy, setBusy] = useState<ShiftPrintMode | 'preview' | null>(null);
  const [preview, setPreview] = useState<ShiftSummary | null>(null);
  const [printing, setPrinting] = useState(false);
  const thermal = canPrint();
  const a4 = canPrintPage();

  async function print(mode: ShiftPrintMode) {
    setBusy(mode);
    try {
      await printShiftWithToast(api, shiftId, mode);
    } finally {
      setBusy(null);
    }
  }

  async function openPreview() {
    setBusy('preview');
    try {
      setPreview(await fetchShiftSummary(api, shiftId));
    } catch (e) {
      toast.error(`${t.loadFailed}: ${printErrorMessage(e)}`);
    } finally {
      setBusy(null);
    }
  }

  async function printPreview(summary: ShiftSummary) {
    setPrinting(true);
    try {
      await printShiftSheet(summary);
    } catch (e) {
      toast.error(t.failed(printErrorMessage(e)));
    } finally {
      setPrinting(false);
    }
  }

  const cls = (main: boolean) =>
    `${main && primary ? btnPrimary : btnSecondary} inline-flex items-center gap-1`;
  return (
    <>
      {thermal && (
        <button
          type="button"
          className={cls(true)}
          disabled={busy !== null}
          onClick={() => void print('thermal')}
        >
          <Printer size={14} />
          {busy === 'thermal' ? t.sending : thermalLabel}
        </button>
      )}
      {a4 && (
        <button
          type="button"
          className={cls(!thermal)}
          disabled={busy !== null}
          onClick={() => void print('a4')}
        >
          <FileText size={14} />
          {busy === 'a4' ? t.sending : t.a4}
        </button>
      )}
      <button
        type="button"
        className={cls(false)}
        disabled={busy !== null}
        onClick={() => void openPreview()}
      >
        <Eye size={14} />
        {t.preview}
      </button>
      {preview && (
        <PrintPreviewDialog
          name={t.sheetName}
          onClose={() => setPreview(null)}
          onPrint={() => void printPreview(preview)}
          printing={printing}
        >
          <ShiftCloseSheet summary={preview} />
        </PrintPreviewDialog>
      )}
    </>
  );
}
