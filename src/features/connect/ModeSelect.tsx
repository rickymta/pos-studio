import { useState } from 'react';
import { setMode } from '@/lib/native';
import { vi } from '@/locales/vi';
import { FindServerPage } from './FindServerPage';
import { Centered } from './StatusScreens';

/**
 * Lần đầu mở ứng dụng: chọn Máy chính (lưu dữ liệu, chạy máy chủ nhúng) hoặc Máy bán phụ (tìm
 * máy chính trong mạng rồi ghép nối). Điện thoại để M5.
 */
export function ModeSelect({ onDone }: { onDone: () => void }) {
  const [step, setStep] = useState<'choose' | 'find'>('choose');
  const [error, setError] = useState<string | null>(null);

  if (step === 'find') return <FindServerPage onDone={onDone} onBack={() => setStep('choose')} />;

  async function chooseMain() {
    try {
      await setMode('main');
      onDone();
    } catch {
      setError(vi.mode.failed);
    }
  }

  const option = 'w-full rounded border p-4 text-left';
  return (
    <Centered>
      <div className="w-[28rem] space-y-3 rounded-lg bg-white p-6 text-left shadow">
        <h1 className="text-lg font-semibold">{vi.mode.title}</h1>
        <button
          type="button"
          onClick={() => void chooseMain()}
          className={`${option} border-blue-500 hover:bg-blue-50`}
        >
          <div className="font-medium">{vi.mode.main}</div>
          <div className="text-slate-500">{vi.mode.mainDesc}</div>
        </button>
        <button
          type="button"
          onClick={() => setStep('find')}
          className={`${option} border-blue-500 hover:bg-blue-50`}
        >
          <div className="font-medium">{vi.mode.counter}</div>
          <div className="text-slate-500">{vi.mode.counterDesc}</div>
        </button>
        <div
          className={`${option} cursor-not-allowed border-slate-200 bg-slate-50 text-slate-400`}
          aria-disabled="true"
        >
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
