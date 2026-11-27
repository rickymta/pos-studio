import { useQuery, useQueryClient } from '@tanstack/react-query';
import { useMemo, useState } from 'react';
import type { ReactNode } from 'react';
import { RouterProvider } from 'react-router';
import { LoginPage } from '@/features/auth/LoginPage';
import { SetupPage } from '@/features/setup/SetupPage';
import { EventsBridge } from '@/lib/api/EventsBridge';
import { ApiProvider, useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { getConnection, setMode } from '@/lib/native';
import type { DeviceMode } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { createAppRouter } from './router';

type Health = components['schemas']['HealthResponse'];

function Centered({ children }: { children: ReactNode }) {
  return <div className="flex h-full items-center justify-center p-8 text-center">{children}</div>;
}

function ModeSelect({ onDone }: { onDone: () => void }) {
  const [error, setError] = useState<string | null>(null);

  async function choose(mode: DeviceMode) {
    try {
      await setMode(mode);
      onDone();
    } catch {
      setError(vi.mode.failed);
    }
  }

  const soon = 'cursor-not-allowed rounded border border-slate-200 bg-slate-50 p-4 text-slate-400';
  return (
    <Centered>
      <div className="w-[28rem] space-y-3 rounded-lg bg-white p-6 text-left shadow">
        <h1 className="text-lg font-semibold">{vi.mode.title}</h1>
        <button
          type="button"
          onClick={() => void choose('main')}
          className="w-full rounded border border-blue-500 p-4 text-left hover:bg-blue-50"
        >
          <div className="font-medium">{vi.mode.main}</div>
          <div className="text-slate-500">{vi.mode.mainDesc}</div>
        </button>
        <div className={soon} aria-disabled="true">
          {vi.mode.counter} — {vi.common.comingSoon}
        </div>
        <div className={soon} aria-disabled="true">
          {vi.mode.mobile} — {vi.common.comingSoon}
        </div>
        {error && (
          <p role="alert" className="text-red-600">
            {error}
          </p>
        )}
      </div>
    </Centered>
  );
}

function Authed() {
  const router = useMemo(() => createAppRouter(), []);
  const sessionToken = useSession((s) => s.sessionToken);
  return (
    <>
      <EventsBridge key={sessionToken} />
      <RouterProvider router={router} />
    </>
  );
}

/** Health → Setup | Login | giao diện chính. */
function Gate() {
  const api = useApi();
  const hasSession = useSession((s) => s.sessionToken !== undefined);
  const health = useQuery({
    queryKey: ['health'],
    queryFn: () => api.get<Health>('/api/v1/health'),
  });

  if (health.isPending) return <Centered>{vi.app.loading}</Centered>;
  if (health.isError) {
    return (
      <Centered>
        <div className="space-y-3">
          <p>{vi.connection.unreachable}</p>
          <button
            type="button"
            onClick={() => void health.refetch()}
            className="rounded bg-blue-600 px-4 py-2 text-white"
          >
            {vi.common.retry}
          </button>
        </div>
      </Centered>
    );
  }
  if (health.data.setup_required) return <SetupPage />;
  if (!hasSession) return <LoginPage />;
  return <Authed />;
}

export function App() {
  const queryClient = useQueryClient();
  const conn = useQuery({
    queryKey: ['connection'],
    queryFn: getConnection,
    staleTime: Infinity,
  });

  if (conn.isPending) return <Centered>{vi.app.loading}</Centered>;
  if (conn.isError) return <Centered>{vi.error.unknown}</Centered>;
  const info = conn.data;

  if (info.mode === null) {
    return (
      <ModeSelect onDone={() => void queryClient.invalidateQueries({ queryKey: ['connection'] })} />
    );
  }
  if (info.error) {
    return (
      <Centered>
        {info.error === 'PORT_IN_USE' ? vi.connection.portInUse : vi.connection.serverStartFailed}
      </Centered>
    );
  }
  if (!info.base_url) return <Centered>{vi.connection.unreachable}</Centered>;

  return (
    <ApiProvider key={info.base_url} baseUrl={info.base_url} mode={info.mode}>
      <Gate />
    </ApiProvider>
  );
}
