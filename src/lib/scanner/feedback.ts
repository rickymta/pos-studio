import { invoke } from '@tauri-apps/api/core';
import { canScanCamera } from '@/lib/native';

const BEEP_MS = 80;
const TONE_HZ = { ok: 880, error: 220 } as const;

let audio: AudioContext | null = null;

function beep(kind: 'ok' | 'error') {
  const Ctx =
    window.AudioContext ??
    (window as unknown as { webkitAudioContext?: typeof AudioContext }).webkitAudioContext;
  if (!Ctx) return;
  audio ??= new Ctx();
  const osc = audio.createOscillator();
  const gain = audio.createGain();
  osc.type = 'square';
  osc.frequency.value = TONE_HZ[kind];
  gain.gain.value = 0.08;
  osc.connect(gain).connect(audio.destination);
  const t = audio.currentTime;
  osc.start(t);
  osc.stop(t + BEEP_MS / 1000);
}

async function vibrate(kind: 'ok' | 'error') {
  // Bản JS 2.5 của plugin chưa có hàm `vibrate`; lệnh có trong vỏ (quyền `allow-vibrate`).
  if (canScanCamera()) {
    await invoke('plugin:barcode-scanner|vibrate');
    return;
  }
  navigator.vibrate?.(kind === 'ok' ? 50 : [60, 60, 60]);
}

/** Rung + bíp sau một lần quét (ok 880 Hz, lỗi 220 Hz, 80 ms). Mọi lỗi bị nuốt. */
export function scanFeedback(kind: 'ok' | 'error'): void {
  try {
    beep(kind);
  } catch {
    // Không có âm thanh: bỏ qua.
  }
  try {
    void vibrate(kind).catch(() => {});
  } catch {
    // Không rung được: bỏ qua.
  }
}
