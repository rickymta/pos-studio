/** Mốc ms và bộ đếm 12 bit của id sinh gần nhất, để id trong cùng 1 ms vẫn tăng dần. */
let lastMs = -1;
let seq = 0;

const hex = (b: number) => b.toString(16).padStart(2, '0');

/**
 * UUID v7 (RFC 9562) chữ thường có gạch nối, đúng dạng `ids::is_uuid_v7` của máy chính chấp nhận:
 * 48 bit thời điểm (ms), nibble phiên bản `7`, 12 bit bộ đếm, biến thể `10xx`, còn lại ngẫu nhiên.
 * Đồng hồ lùi hoặc nhiều id trong cùng 1 ms thì dùng tiếp mốc cũ và tăng bộ đếm (tràn thì sang
 * ms kế tiếp), nên các id luôn tăng dần trong một phiên chạy.
 */
export function uuid7(now: number = Date.now()): string {
  const b = new Uint8Array(16);
  crypto.getRandomValues(b);
  if (now > lastMs) {
    lastMs = now;
    // Bắt đầu ở nửa dưới để còn chỗ tăng trong cùng 1 ms.
    seq = ((b[6]! << 8) | b[7]!) & 0x7ff;
  } else if (seq < 0xfff) {
    seq++;
  } else {
    lastMs++;
    seq = 0;
  }
  const ms = lastMs;
  const hi = Math.floor(ms / 0x1_0000_0000); // 16 bit cao
  const lo = ms % 0x1_0000_0000; // 32 bit thấp
  b[0] = (hi >>> 8) & 0xff;
  b[1] = hi & 0xff;
  b[2] = (lo >>> 24) & 0xff;
  b[3] = (lo >>> 16) & 0xff;
  b[4] = (lo >>> 8) & 0xff;
  b[5] = lo & 0xff;
  b[6] = 0x70 | (seq >>> 8);
  b[7] = seq & 0xff;
  b[8] = 0x80 | (b[8]! & 0x3f);
  const h = Array.from(b, hex).join('');
  return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
}
