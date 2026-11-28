import { createDeduper } from './dedupe';

describe('createDeduper', () => {
  it('createDeduper: cùng mã trong 1,5 s bị bỏ; sau 1,5 s hoặc mã khác thì nhận', () => {
    let now = 10_000;
    const accept = createDeduper(1500, () => now);
    expect(accept('8934588012345')).toBe(true);
    now += 400;
    expect(accept('8934588012345')).toBe(false);
    now += 1099;
    expect(accept('8934588012345')).toBe(false);
    // Mã khác nhận ngay, và trở thành "mã vừa nhận".
    expect(accept('8935049500018')).toBe(true);
    expect(accept('8934588012345')).toBe(true);
    now += 1500;
    expect(accept('8934588012345')).toBe(true);
  });

  it('arm: cửa sổ tính lại từ lúc xử lý xong mã, kể cả khi đang trong cửa sổ cũ', () => {
    let now = 10_000;
    const accept = createDeduper(1500, () => now);
    expect(accept('8934588012345')).toBe(true);
    // POST mất 2 s (có gửi lại) rồi mới xong: món hàng vẫn trước camera.
    now += 2000;
    accept.arm('8934588012345');
    now += 1000;
    expect(accept('8934588012345')).toBe(false);
    now += 600;
    expect(accept('8934588012345')).toBe(true);
    // arm trong cửa sổ cũ vẫn dời mốc.
    now += 1000;
    accept.arm('8934588012345');
    now += 1000;
    expect(accept('8934588012345')).toBe(false);
  });
});
