import { vi } from '@/locales/vi';
import { COUNT_KEYS } from './importModel';
import type { ImportCounts } from './importModel';

/** Bảng tóm tắt số lượng của một báo cáo nhập (xem trước, nhập, dữ liệu mẫu). */
export function ImportSummary({ counts, title }: { counts: ImportCounts; title: string }) {
  return (
    <table className="w-full max-w-md border-collapse" aria-label={title}>
      <tbody>
        {COUNT_KEYS.map((k) => (
          <tr key={k} className="border-b border-slate-100">
            <th scope="row" className="py-1 pr-3 text-left font-normal text-slate-600">
              {vi.import.counts[k]}
            </th>
            <td className="py-1 text-right font-medium">{counts[k]}</td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
