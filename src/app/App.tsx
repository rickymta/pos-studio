import { useQuery, useQueryClient } from '@tanstack/react-query';
import { FindServerPage } from '@/features/connect/FindServerPage';
import { ModeSelect } from '@/features/connect/ModeSelect';
import { Centered } from '@/features/connect/StatusScreens';
import { ApiProvider } from '@/lib/api/hooks';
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

  if (info.mode === null) return <ModeSelect onDone={refresh} />;
  if (info.error) {
    return (
      <Centered>
        {info.error === 'PORT_IN_USE' ? vi.connection.portInUse : vi.connection.serverStartFailed}
      </Centered>
    );
  }
  if (!info.base_url) {
    // Quầy phụ chưa có địa chỉ máy chính (vd. cấu hình cũ): tìm máy chính.
    if (info.mode === 'counter') return <FindServerPage onDone={refresh} />;
    return <Centered>{vi.connection.unreachable}</Centered>;
  }

  return (
    <ApiProvider key={info.base_url} baseUrl={info.base_url} mode={info.mode}>
      <Gate conn={info} />
    </ApiProvider>
  );
}
