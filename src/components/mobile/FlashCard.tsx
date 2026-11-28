/** Kết quả ngắn của lần quét vừa rồi. */
export interface Flash {
  kind: 'ok' | 'error';
  text: string;
}

/**
 * Dải kết quả quét, dùng cả trong lớp phủ camera: khi đang quét mọi thứ ngoài lớp phủ bị ẩn
 * (`html.scanning`, A5), toast cũng vậy, nên lỗi phải hiện ở đây.
 */
export function FlashCard({ flash }: { flash: Flash }) {
  return (
    <p
      role={flash.kind === 'error' ? 'alert' : 'status'}
      data-flash={flash.kind}
      className={`rounded-lg px-3 py-2 text-base font-medium ${
        flash.kind === 'ok' ? 'bg-emerald-50 text-emerald-800' : 'bg-red-50 text-red-700'
      }`}
    >
      {flash.text}
    </p>
  );
}
