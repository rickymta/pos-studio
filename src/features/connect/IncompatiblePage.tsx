import { btnPrimary, btnSecondary } from '@/components/styles';
import { UpdateSection } from '@/features/backup/UpdateSection';
import { canPickFiles } from '@/lib/native';
import { vi } from '@/locales/vi';
import { compareApi } from './connectModel';

interface IncompatibleProps {
  /** Phiên bản API của máy chính. */
  server: string;
  /** Bản ứng dụng của máy chính (nếu biết). */
  serverApp?: string;
  /** Phiên bản API của thiết bị này. */
  client: string;
  onRetry: () => void;
  onBack?: () => void;
}

/**
 * Máy chính và thiết bị này khác phiên bản API: nói rõ phải cập nhật **thiết bị này** hay **máy
 * chính trước** (spec 5.4, N13).
 */
export function IncompatiblePage({
  server,
  serverApp,
  client,
  onRetry,
  onBack,
}: IncompatibleProps) {
  // Máy chính đã báo lệch mà số lại bằng nhau (không thể xảy ra) thì coi như thiết bị này cũ.
  const compat = compareApi(client, server);
  const message =
    compat === 'update-main'
      ? vi.incompatible.updateMain(serverApp)
      : vi.incompatible.updateThis(serverApp, server, client);
  return (
    <div className="flex h-full min-h-screen items-center justify-center p-4 sm:p-8">
      <div role="alert" className="w-full max-w-lg space-y-4 rounded-lg bg-white p-5 shadow sm:p-6">
        <h1 className="text-lg font-semibold">{vi.incompatible.title}</h1>
        <p>{message}</p>
        {/* Ứng dụng desktop: kiểm / cài bản mới ngay tại đây (V15). */}
        {canPickFiles() && <UpdateSection />}
        <div className="flex justify-end gap-2">
          {onBack && (
            <button type="button" className={`${btnSecondary} min-h-11`} onClick={onBack}>
              {vi.connect.back}
            </button>
          )}
          <button type="button" className={`${btnPrimary} min-h-11`} onClick={onRetry}>
            {vi.common.retry}
          </button>
        </div>
      </div>
    </div>
  );
}
