import { looksLikePairQr, parsePairQr } from './pairQr';

const OK =
  'posstudio://pair?v=1&s=store-1&c=123456&u=http://192.168.1.10:47615&u=http://10.0.0.2:47615';

describe('parsePairQr', () => {
  it('parsePairQr: payload hợp lệ → storeId, code, urls; v=2, c 5 số, thiếu s, URL rác → null; giữ thứ tự u', () => {
    expect(parsePairQr(OK)).toEqual({
      storeId: 'store-1',
      code: '123456',
      urls: ['http://192.168.1.10:47615', 'http://10.0.0.2:47615'],
    });
    // Khoảng trắng hai đầu (dán từ chỗ khác) vẫn đọc được; thứ tự u giữ nguyên.
    expect(
      parsePairQr(
        ' posstudio://pair?v=1&s=s&c=000001&u=http://10.0.0.2:5000&u=http://192.168.1.9:47615 ',
      )?.urls,
    ).toEqual(['http://10.0.0.2:5000', 'http://192.168.1.9:47615']);
    // Bỏ địa chỉ rác, giữ địa chỉ tốt.
    expect(
      parsePairQr('posstudio://pair?v=1&s=s&c=123456&u=http://[::1]junk&u=http://10.0.0.2:47615')
        ?.urls,
    ).toEqual(['http://10.0.0.2:47615']);

    for (const bad of [
      OK.replace('v=1', 'v=2'),
      OK.replace('c=123456', 'c=12345'),
      OK.replace('c=123456', 'c=12345a'),
      OK.replace('s=store-1&', ''),
      OK.replace('s=store-1', 's='),
      'posstudio://pair?v=1&s=store-1&c=123456',
      'posstudio://pair?v=1&s=store-1&c=123456&u=http://[::1]junk',
      'posstudio://other?v=1&s=store-1&c=123456&u=http://10.0.0.2:47615',
      'https://example.com/?v=1&s=store-1&c=123456&u=http://10.0.0.2:47615',
      '8934588012345',
      '',
    ]) {
      expect(parsePairQr(bad), bad).toBeNull();
    }
  });

  it('looksLikePairQr chỉ nhận chuỗi posstudio://', () => {
    expect(looksLikePairQr(OK)).toBe(true);
    expect(looksLikePairQr('  POSSTUDIO://pair?v=9')).toBe(true);
    expect(looksLikePairQr('8934588012345')).toBe(false);
    expect(looksLikePairQr('192.168.1.10')).toBe(false);
  });
});
