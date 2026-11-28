import { ScanBarcode } from 'lucide-react';
import { useState } from 'react';
import type { ReactNode } from 'react';
import { useBarcodeScanner } from '@/hooks/useBarcodeScanner';
import { canScanCamera } from '@/lib/native';
import type { Deduper } from '@/lib/scanner/dedupe';
import { vi } from '@/locales/vi';
import { CameraScanner } from './CameraScanner';
import type { ScanNext } from './CameraScanner';
import { ManualCodeInput } from './ManualCodeInput';

export type ScanSource = 'camera' | 'manual' | 'keyboard';

export interface ScanBarProps {
  /** Một mã từ camera, ô nhập tay hoặc máy quét Bluetooth / USB. Trả `'stop'` để đóng camera. */
  onCode: (code: string, source: ScanSource) => Promise<ScanNext | void> | ScanNext | void;
  /** Chuỗi QR ghép nối dán vào ô nhập tay (A9). */
  onQr?: (text: string) => unknown;
  /** Camera quét liên tục (kiểm kho, nhập hàng). */
  continuous?: boolean;
  disabled?: boolean;
  /** Hướng dẫn trên khung ngắm. */
  hint?: string;
  /** Thẻ hiện trong lớp phủ camera (mã vừa quét). */
  overlay?: ReactNode;
  placeholder?: string;
  /** Chữ trên nút gửi của ô nhập tay (mặc định "Thêm"). */
  submitLabel?: string;
  /**
   * Điều khiển lớp phủ camera từ bên ngoài (vd. mở lại camera sau khi thêm hàng, "Quét tiếp").
   * Không truyền thì ScanBar tự giữ trạng thái.
   */
  camera?: boolean;
  onCameraChange?: (open: boolean) => void;
  /** Bộ chống trùng của camera dùng chung giữa các lần mở (xem `CameraScanner`). */
  dedupe?: Deduper;
}

/**
 * Thanh dưới cùng của các màn quét: nút "Quét camera" (chỉ bản Android), ô nhập mã tay, và
 * máy quét giả lập bàn phím (`useBarcodeScanner`).
 */
export function ScanBar({
  onCode,
  onQr,
  continuous = false,
  disabled = false,
  hint,
  overlay,
  placeholder,
  submitLabel,
  camera: cameraProp,
  onCameraChange,
  dedupe,
}: ScanBarProps) {
  const [cameraState, setCameraState] = useState(false);
  const camera = cameraProp ?? cameraState;
  const setCamera = (open: boolean) => {
    setCameraState(open);
    onCameraChange?.(open);
  };
  useBarcodeScanner((code) => void onCode(code, 'keyboard'), { enabled: !disabled && !camera });

  return (
    <div className="space-y-2 border-t border-slate-200 bg-white p-3">
      {canScanCamera() && (
        <button
          type="button"
          disabled={disabled}
          onClick={() => setCamera(true)}
          className="flex min-h-12 w-full items-center justify-center gap-2 rounded-lg bg-slate-900 text-base font-medium text-white disabled:opacity-50"
        >
          <ScanBarcode size={20} />
          {vi.scanner.camera}
        </button>
      )}
      <ManualCodeInput
        onCode={(code) => onCode(code, 'manual')}
        onQr={onQr}
        disabled={disabled}
        placeholder={placeholder}
        submitLabel={submitLabel}
      />
      {camera && (
        <CameraScanner
          continuous={continuous}
          hint={hint}
          dedupe={dedupe}
          onClose={() => setCamera(false)}
          onCode={async (code) => (await onCode(code, 'camera')) ?? 'continue'}
        >
          {overlay}
        </CameraScanner>
      )}
    </div>
  );
}
