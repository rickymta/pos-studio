import { useEffect, useState } from 'react';
import type { FormEvent } from 'react';
import { btnPrimary, btnSecondary, inputCls } from '@/components/styles';
import { apiVersion, createApiClient } from '@/lib/api/client';
import type { VersionMismatch } from '@/lib/api/client';
import type { components } from '@/lib/api/schema';
import { canDiscover, discoverServers, setMode } from '@/lib/native';
import type { DiscoveredServer } from '@/lib/native';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';
import { compareApi, normalizeServerInput } from './connectModel';
import { IncompatiblePage } from './IncompatiblePage';

type Health = components['schemas']['HealthResponse'];

/** Thời gian tìm máy chính qua mDNS mỗi lượt. */
const DISCOVER_MS = 3000;

type Check =
  | { kind: 'ok' }
  | { kind: 'unreachable' }
  | { kind: 'not-setup' }
  | { kind: 'incompatible'; server: string; serverApp?: string };

/** Gọi `GET /health` của địa chỉ (không token) và xét có dùng được làm máy chính không. */
async function checkServer(url: string): Promise<Check> {
  let mismatch: VersionMismatch | null = null;
  const client = createApiClient({
    baseUrl: url,
    getTokens: () => ({}),
    onUnauthenticated: () => {},
    onVersionMismatch: (m) => {
      mismatch = m;
    },
  });
  let health: Health;
  try {
    health = await client.get<Health>('/api/v1/health');
  } catch {
    const m = mismatch as VersionMismatch | null;
    return m
      ? { kind: 'incompatible', server: m.server, serverApp: m.serverApp }
      : { kind: 'unreachable' };
  }
  if (compareApi(apiVersion(), health.api_version) !== 'ok') {
    return { kind: 'incompatible', server: health.api_version, serverApp: health.app_version };
  }
  if (health.setup_required) return { kind: 'not-setup' };
  return { kind: 'ok' };
}

/**
 * Quầy phụ chọn máy chính: danh sách tìm được qua mDNS (ứng dụng desktop) và ô nhập địa chỉ tay
 * (luôn có, vì mDNS hay bị chặn). Địa chỉ dùng được thì lưu chế độ `counter` rồi `onDone`.
 */
export function FindServerPage({ onDone, onBack }: { onDone: () => void; onBack?: () => void }) {
  const discover = canDiscover();
  // `null`: đang tìm.
  const [servers, setServers] = useState<DiscoveredServer[] | null>(discover ? null : []);
  const [round, setRound] = useState(0);
  const [input, setInput] = useState('');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [incompatible, setIncompatible] = useState<{
    urls: string[];
    server: string;
    serverApp?: string;
  } | null>(null);

  useEffect(() => {
    if (!discover) return;
    let alive = true;
    discoverServers(DISCOVER_MS)
      .then((list) => alive && setServers(list))
      .catch(() => alive && setServers([]));
    return () => {
      alive = false;
    };
  }, [discover, round]);

  /** Thử lần lượt các địa chỉ (máy chính có thể có nhiều IP), dừng ở địa chỉ đầu tiên trả lời. */
  async function tryUrls(urls: string[]) {
    setBusy(true);
    setError(null);
    setIncompatible(null);
    try {
      for (const url of urls) {
        const r = await checkServer(url);
        if (r.kind === 'unreachable') continue;
        if (r.kind === 'incompatible') {
          setIncompatible({ urls, server: r.server, serverApp: r.serverApp });
          return;
        }
        if (r.kind === 'not-setup') {
          setError(vi.connect.notSetUp);
          return;
        }
        // Quầy phụ phải ghép nối riêng: bỏ token cũ trong bộ nhớ (vỏ còn giữ thì nạp lại sau).
        useSession.getState().clearDevice();
        try {
          await setMode('counter', url);
        } catch {
          setError(vi.connect.invalidUrl);
          return;
        }
        onDone();
        return;
      }
      setError(vi.connect.unreachableUrl(urls[0] ?? ''));
    } finally {
      setBusy(false);
    }
  }

  function submit(e: FormEvent) {
    e.preventDefault();
    const url = normalizeServerInput(input);
    if (!url) {
      setError(vi.connect.invalidUrl);
      return;
    }
    void tryUrls([url]);
  }

  if (incompatible) {
    return (
      <IncompatiblePage
        server={incompatible.server}
        serverApp={incompatible.serverApp}
        client={apiVersion()}
        onRetry={() => void tryUrls(incompatible.urls)}
        onBack={() => setIncompatible(null)}
      />
    );
  }

  return (
    <div className="flex h-full min-h-screen items-center justify-center p-8">
      <div className="w-[32rem] space-y-4 rounded-lg bg-white p-6 shadow">
        <h1 className="text-lg font-semibold">{vi.connect.findTitle}</h1>

        {discover && (
          <section className="space-y-2">
            <div className="flex items-center justify-between">
              <h2 className="font-medium">{vi.connect.found}</h2>
              <button
                type="button"
                className={btnSecondary}
                disabled={servers === null || busy}
                onClick={() => {
                  setServers(null);
                  setRound((r) => r + 1);
                }}
              >
                {vi.connect.searchAgain}
              </button>
            </div>
            {servers === null ? (
              <p className="text-slate-500">{vi.connect.searching}</p>
            ) : servers.length === 0 ? (
              <p className="text-slate-500">{vi.connect.noneFound}</p>
            ) : (
              <ul className="divide-y divide-slate-200 rounded border border-slate-200">
                {servers.map((s) => (
                  <li key={s.instance}>
                    <button
                      type="button"
                      disabled={busy || s.urls.length === 0}
                      onClick={() => void tryUrls(s.urls)}
                      className="w-full px-3 py-2 text-left hover:bg-blue-50 disabled:opacity-50"
                    >
                      <div className="font-medium">{s.store_name || s.instance}</div>
                      <div className="text-slate-500">
                        {s.urls[0] ?? ''} · {vi.connect.serverLine(s.api_version, s.app_version)}
                      </div>
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </section>
        )}

        <form onSubmit={submit} className="space-y-2">
          <label className="block">
            <span className="mb-1 block font-medium">{vi.connect.manualLabel}</span>
            <input
              className={inputCls}
              value={input}
              placeholder={vi.connect.manualPlaceholder}
              autoFocus={!discover}
              onChange={(e) => setInput(e.target.value)}
            />
            <span className="mt-1 block text-slate-500">{vi.connect.manualHint}</span>
          </label>
          {error && (
            <p role="alert" className="text-red-600">
              {error}
            </p>
          )}
          <div className="flex justify-end gap-2">
            {onBack && (
              <button type="button" className={btnSecondary} onClick={onBack}>
                {vi.connect.back}
              </button>
            )}
            <button type="submit" className={btnPrimary} disabled={busy || !input.trim()}>
              {busy ? vi.connect.checking : vi.connect.connect}
            </button>
          </div>
        </form>
      </div>
    </div>
  );
}
