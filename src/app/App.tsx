import { useQuery, useQueryClient } from '@tanstack/react-query';
import { FindServerPage } from '@/features/connect/FindServerPage';
import { MobileConnectPage } from '@/features/connect/MobileConnectPage';
import { ModeSelect } from '@/features/connect/ModeSelect';
import { Centered } from '@/features/connect/StatusScreens';
import { isMainConflict } from '@/features/standby/standbyModel';
import { SupersededScreen } from '@/features/standby/SupersededScreen';
import { ApiProvider } from '@/lib/api/hooks';
import { wantsMobileUi } from '@/lib/native';
import { vi } from '@/locales/vi';
import { Gate } from './Gate';
import { loadConnection } from './loadConnection';

export function App() {
  const queryClient = useQueryClient();
  const conn = useQuery({
    queryKey: ['connection'],
    queryFn: loadConnection,
    staleTime: Infinity,
  });
  const refresh = () => void queryClient.invalidateQueries({ queryKey: ['connection'] });

  if (conn.isPending) return <Centered>{vi.app.loading}</Centered>;
  if (conn.isError) return <Centered>{vi.error.unknown}</Centered>;
  const info = conn.data;

  if (info.mode === null) {
    // Android (và `?mode=mobile` trên trình duyệt) không có màn chọn chế độ (A3).
    return wantsMobileUi(info) ? (
      <MobileConnectPage onDone={refresh} />
    ) : (
      <ModeSelect onDone={refresh} />
    );
  }
  if (isMainConflict(info.error)) {
    // Chặn hai máy chính (V12): máy chính này đã bị thay / máy chính khác đang chạy.
    return <SupersededScreen code={info.error} url={info.error_url} onDone={refresh} />;
  }
  if (info.error) {
    return (
      <Centered>
        {info.error === 'PORT_IN_USE' ? vi.connection.portInUse : vi.connection.serverStartFailed}
      </Centered>
    );
  }
  if (!info.base_url) {
    // Thiết bị khách chưa có địa chỉ máy chính (vd. cấu hình cũ): tìm / kết nối máy chính.
    if (info.mode === 'mobile') return <MobileConnectPage onDone={refresh} />;
    if (info.mode === 'counter') return <FindServerPage onDone={refresh} />;
    return <Centered>{vi.connection.unreachable}</Centered>;
  }

  return (
    <ApiProvider key={info.base_url} baseUrl={info.base_url} mode={info.mode}>
      <Gate conn={info} />
    </ApiProvider>
  );
}
