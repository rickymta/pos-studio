// Nút "Xuất Excel" của một báo cáo: tải `/api/v1/reports/<kind>.xlsx` với đúng tham số đang xem,
// lưu bằng `<a download>` (T11). Tên file do máy chính đặt (`Content-Disposition`), dự phòng tên
// dựng ở giao diện theo cùng quy tắc.
import { Download, LoaderCircle } from 'lucide-react';
import { useState } from 'react';
import { btnSecondary } from '@/components/styles';
import { saveDownload } from '@/lib/api/client';
import { errorMessage } from '@/lib/api/errors';
import { useApi } from '@/lib/api/hooks';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { reportFileName } from './reportModel';

const t = vi.reports;

export function ExportButton({
  path,
  query,
  fileKind,
}: {
  /** vd. `sales.xlsx`. */
  path: string;
  query: Record<string, string | number | boolean | undefined>;
  /** Tiền tố tên file dự phòng, vd. `doanh-thu`. */
  fileKind: string;
}) {
  const api = useApi();
  const [busy, setBusy] = useState(false);

  async function run() {
    setBusy(true);
    try {
      const { blob, filename } = await api.downloadFile(`/api/v1/reports/${path}`, query);
      const name =
        filename ?? reportFileName(fileKind, String(query.from ?? ''), String(query.to ?? ''));
      if (await saveDownload(blob, name)) toast.success(t.exported(name));
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <button
      type="button"
      onClick={() => void run()}
      disabled={busy}
      aria-busy={busy}
      className={`${btnSecondary} inline-flex items-center gap-1`}
    >
      {busy ? <LoaderCircle size={14} className="animate-spin" /> : <Download size={14} />}
      {busy ? t.exporting : t.exportExcel}
    </button>
  );
}
