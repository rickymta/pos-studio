import { useQueryClient } from '@tanstack/react-query';
import { Download, FileUp, Upload } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { RequirePermission } from '@/app/RequirePermission';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { useWriteLock } from '@/hooks/useWriteLock';
import { saveDownload } from '@/lib/api/client';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { invalidateImported, issueSheets, summarize } from './importModel';
import type { ImportIssue, ImportReport } from './importModel';
import { ImportSummary } from './ImportSummary';

const t = vi.import;

function Step({ title, desc, children }: { title: string; desc?: string; children: ReactNode }) {
  return (
    <section className="space-y-3 rounded-lg bg-white p-5 shadow-sm">
      <div>
        <h2 className="font-semibold">{title}</h2>
        {desc && <p className="mt-1 text-slate-500">{desc}</p>}
      </div>
      {children}
    </section>
  );
}

function IssuesTable({ errors }: { errors: ImportIssue[] }) {
  const [sheet, setSheet] = useState('');
  const sheets = issueSheets(errors);
  const shown = sheet === '' ? errors : errors.filter((e) => e.sheet === sheet);
  const th = 'px-3 py-2 text-left font-medium text-slate-600';
  return (
    <div className="space-y-2">
      <label className="flex items-center gap-2">
        <span className="text-slate-600">{t.sheetFilter}</span>
        <select
          value={sheet}
          onChange={(e) => setSheet(e.target.value)}
          className={`${inputCls} w-56`}
        >
          <option value="">{t.allSheets}</option>
          {sheets.map((name) => (
            <option key={name} value={name}>
              {name || t.general}
            </option>
          ))}
        </select>
      </label>
      <div className="max-h-96 overflow-auto rounded border border-slate-200">
        <table className="w-full border-collapse" aria-label={t.errors}>
          <thead className="sticky top-0 bg-slate-50">
            <tr className="border-b border-slate-200">
              <th className={`${th} w-36`}>{t.col.sheet}</th>
              <th className={`${th} w-20 text-right`}>{t.col.row}</th>
              <th className={`${th} w-44`}>{t.col.column}</th>
              <th className={th}>{t.col.message}</th>
            </tr>
          </thead>
          <tbody>
            {shown.map((e, i) => (
              <tr key={`${e.sheet}-${e.row}-${i}`} className="border-b border-slate-100">
                <td className="px-3 py-1.5">{e.sheet || t.general}</td>
                <td className="px-3 py-1.5 text-right">{e.row > 0 ? e.row : '—'}</td>
                <td className="px-3 py-1.5">{e.column ?? '—'}</td>
                <td className="px-3 py-1.5 text-red-700">{e.message}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </div>
  );
}

function ImportContent() {
  const api = useApi();
  const qc = useQueryClient();
  const [file, setFile] = useState<File | null>(null);
  const [report, setReport] = useState<ImportReport | null>(null);
  /** Báo cáo hiện tại là kết quả `commit` thành công: không cho nhập lại cùng file. */
  const [committed, setCommitted] = useState(false);
  const [busy, setBusy] = useState<'preview' | 'commit' | 'download' | null>(null);
  const writeLocked = useWriteLock();

  async function download(path: string, filename: string) {
    setBusy('download');
    try {
      await saveDownload(await api.download(path), filename);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function preview(f: File) {
    setFile(f);
    setReport(null);
    setCommitted(false);
    setBusy('preview');
    try {
      setReport(await api.upload<ImportReport>('/api/v1/imports/preview', f));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  async function commit() {
    if (!file) return;
    setBusy('commit');
    try {
      const r = await api.upload<ImportReport>('/api/v1/imports/commit', file);
      setReport(r);
      if (r.ok) {
        setCommitted(true);
        invalidateImported(qc);
        toast.success(t.committed(summarize(r.counts)));
      } else {
        toast.error(t.commitFailed);
      }
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(null);
    }
  }

  const canCommit =
    file !== null && report?.ok === true && !committed && busy === null && !writeLocked;
  return (
    <div className="max-w-5xl space-y-4 p-4">
      <h1 className="text-lg font-semibold">{t.title}</h1>

      <Step title={t.step1} desc={t.step1Desc}>
        <div className="flex flex-wrap gap-2">
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void download('/api/v1/imports/template.xlsx', t.templateFileName)}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Download size={14} />
            {t.template}
          </button>
          <button
            type="button"
            disabled={busy !== null}
            onClick={() => void download('/api/v1/imports/sample.xlsx', t.sampleFileName)}
            className={`${btnSecondary} inline-flex items-center gap-1`}
          >
            <Download size={14} />
            {t.sample}
          </button>
        </div>
      </Step>

      <Step title={t.step2}>
        <div className="flex flex-wrap items-center gap-3">
          <label
            className={`${btnSecondary} inline-flex cursor-pointer items-center gap-1 focus-within:ring-2 focus-within:ring-blue-500 ${
              busy !== null ? 'pointer-events-none opacity-50' : ''
            }`}
          >
            <FileUp size={14} />
            {t.chooseFile}
            <input
              type="file"
              accept=".xlsx,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
              disabled={busy !== null}
              className="sr-only"
              onChange={(e) => {
                const f = e.target.files?.[0];
                // Cho phép chọn lại đúng file đó sau khi sửa.
                e.target.value = '';
                if (f) void preview(f);
              }}
            />
          </label>
          <span className="text-slate-500">
            {busy === 'preview' ? t.checking : (file?.name ?? t.noFile)}
          </span>
        </div>
        {report && (
          <div className="space-y-3">
            <div>
              <h3 className="mb-1 font-medium">{t.summary}</h3>
              <ImportSummary counts={report.counts} title={t.summary} />
            </div>
            {report.ok ? (
              <p className="text-green-700">{t.noErrors}</p>
            ) : (
              <>
                <p className="font-medium text-red-700">{t.errorCount(report.errors.length)}</p>
                <IssuesTable errors={report.errors} />
              </>
            )}
          </div>
        )}
      </Step>

      <Step title={t.step3} desc={t.step3Desc}>
        <button
          type="button"
          disabled={!canCommit}
          onClick={() => void commit()}
          className={`${btnPrimary} inline-flex items-center gap-1`}
        >
          <Upload size={14} />
          {busy === 'commit' ? t.committing : t.commit}
        </button>
      </Step>
    </div>
  );
}

export function ImportPage() {
  return (
    <RequirePermission perm="product.import">
      <ImportContent />
    </RequirePermission>
  );
}
