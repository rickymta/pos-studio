import { CircleCheck, CircleX } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { btnPrimary, btnSecondary } from '@/components/styles';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatDateTime, formatVnd, milliToText } from '@/lib/format';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';

type Report = components['schemas']['IntegrityReportDto'];
type RepairReport = components['schemas']['RepairReportDto'];
const t = vi.backup;

/** Có mục lệch mà "Dựng lại số dư từ sổ" sửa được (số dư, chỉ mục tìm, số chứng từ). */
function repairable(r: Report): boolean {
  return (
    r.stock.length > 0 ||
    r.customer_debt.length > 0 ||
    r.supplier_debt.length > 0 ||
    r.search_index != null ||
    r.sequences.length > 0
  );
}

function Item({ ok, label, children }: { ok: boolean; label: string; children?: ReactNode }) {
  return (
    <li className="py-1.5">
      <div className="flex items-center gap-2">
        {ok ? (
          <CircleCheck size={16} className="text-green-600" aria-label="✓" />
        ) : (
          <CircleX size={16} className="text-red-600" aria-label="✗" />
        )}
        <span className={ok ? '' : 'font-medium text-red-700'}>{label}</span>
      </div>
      {!ok && children && <div className="mt-1 ml-6 space-y-0.5 text-slate-600">{children}</div>}
    </li>
  );
}

/**
 * Kiểm tra toàn vẹn (V6): nhanh (`quick_check`) / đầy đủ (`integrity_check`), từng mục ✓ / ✗; có
 * lệch số dư → "Dựng lại số dư từ sổ" (xác nhận) → `POST /integrity/repair` → kiểm lại.
 */
export function IntegrityPanel() {
  const api = useApi();
  const [report, setReport] = useState<Report | null>(null);
  const [busy, setBusy] = useState<'check' | 'repair' | null>(null);
  const [confirm, setConfirm] = useState(false);

  async function check(quick: boolean) {
    setBusy('check');
    try {
      setReport(await api.get<Report>('/api/v1/integrity', { quick }));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function repair() {
    setConfirm(false);
    const quick = report?.quick ?? true;
    setBusy('repair');
    try {
      await api.post<RepairReport>('/api/v1/integrity/repair');
      toast.success(t.repaired);
    } catch (e) {
      toast.error(errorMessage(e));
      setBusy(null);
      return;
    }
    await check(quick);
  }

  const sqliteOk = report ? report.sqlite.length === 1 && report.sqlite[0] === 'ok' : true;

  return (
    <div className="space-y-3">
      <p className="text-slate-500">{t.integrityHint}</p>
      <div className="flex gap-2">
        <button
          type="button"
          className={btnSecondary}
          disabled={busy !== null}
          onClick={() => void check(true)}
        >
          {t.quickCheck}
        </button>
        <button
          type="button"
          className={btnSecondary}
          disabled={busy !== null}
          onClick={() => void check(false)}
        >
          {t.fullCheck}
        </button>
      </div>
      {busy === 'check' && <p role="status">{t.checking}</p>}
      {report && (
        <div className="space-y-2">
          <p className="text-slate-500">
            {t.checkedAt(formatDateTime(report.checked_at), report.duration_ms)}
          </p>
          <ul className="divide-y divide-slate-100">
            <Item ok={sqliteOk} label={t.items.sqlite}>
              {report.sqlite.map((line, i) => (
                <div key={i}>{line}</div>
              ))}
              <div className="text-red-700">{t.dbBroken}</div>
            </Item>
            <Item ok={report.foreign_keys.total === 0} label={t.items.foreignKeys}>
              <div>{t.fkIssues(report.foreign_keys.total)}</div>
            </Item>
            <Item ok={report.stock.length === 0} label={t.items.stock}>
              {report.stock.map((s) => (
                <div key={`${s.product_id}-${s.lot_id ?? ''}`}>
                  <span className="font-medium">{s.name}</span> ({s.sku}
                  {s.lot_no ? `, ${t.lot(s.lot_no)}` : ''}):{' '}
                  {t.vsLedger(milliToText(s.expected_qty_milli), milliToText(s.actual_qty_milli))}
                </div>
              ))}
            </Item>
            <Item ok={report.customer_debt.length === 0} label={t.items.customerDebt}>
              {report.customer_debt.map((d) => (
                <div key={d.id}>
                  <span className="font-medium">{d.name}</span> ({d.code}):{' '}
                  {t.vsLedger(formatVnd(d.expected), formatVnd(d.actual))}
                </div>
              ))}
            </Item>
            <Item ok={report.supplier_debt.length === 0} label={t.items.supplierDebt}>
              {report.supplier_debt.map((d) => (
                <div key={d.id}>
                  <span className="font-medium">{d.name}</span> ({d.code}):{' '}
                  {t.vsLedger(formatVnd(d.expected), formatVnd(d.actual))}
                </div>
              ))}
            </Item>
            <Item ok={report.search_index == null} label={t.items.searchIndex}>
              {report.search_index && (
                <div>
                  {t.searchIssue(report.search_index.indexed, report.search_index.products)}
                </div>
              )}
            </Item>
            <Item ok={report.sequences.length === 0} label={t.items.sequences}>
              {report.sequences.map((s) => (
                <div key={s.prefix}>{t.seqIssue(s.prefix, s.next_value, s.max_used)}</div>
              ))}
            </Item>
          </ul>
          {report.ok && <p className="text-green-700">{t.allOk}</p>}
          {repairable(report) && (
            <button
              type="button"
              className={btnPrimary}
              disabled={busy !== null}
              onClick={() => setConfirm(true)}
            >
              {t.repair}
            </button>
          )}
        </div>
      )}
      <ConfirmDialog
        open={confirm}
        title={t.repairTitle}
        body={t.repairBody}
        confirmLabel={t.repair}
        onConfirm={() => void repair()}
        onCancel={() => setConfirm(false)}
      />
    </div>
  );
}
