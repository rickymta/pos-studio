import { cleanCode, compareApi, formatCode, normalizeServerInput } from './connectModel';

describe('connectModel', () => {
  it('normalizeServerInput: IP trơn thêm http và cổng 47615; IP:cổng giữ cổng; "http://[::1]junk" → null', () => {
    expect(normalizeServerInput('192.168.1.10')).toBe('http://192.168.1.10:47615');
    expect(normalizeServerInput(' 192.168.1.10:5000/ ')).toBe('http://192.168.1.10:5000');
    expect(normalizeServerInput('may-chinh.local')).toBe('http://may-chinh.local:47615');
    expect(normalizeServerInput('[::1]')).toBe('http://[::1]:47615');
    expect(normalizeServerInput('[fe80::1]:5000')).toBe('http://[fe80::1]:5000');
    expect(normalizeServerInput('http://192.168.1.10')).toBe('http://192.168.1.10');
    expect(normalizeServerInput('https://may-chinh.local:443/')).toBe(
      'https://may-chinh.local:443',
    );
    for (const bad of [
      '',
      '   ',
      'http://[::1]junk',
      'http://[::1]:',
      'ftp://x',
      'http://',
      'http://host/path',
      'host:abc',
      'host:0',
      'host:99999',
      'a b',
      'user@host',
      '[::1',
    ]) {
      expect(normalizeServerInput(bad), bad).toBeNull();
    }
  });

  it('compareApi: "1" vs "1" ok; "1" vs "2" update-this; "2" vs "1" update-main', () => {
    expect(compareApi('1', '1')).toBe('ok');
    expect(compareApi('1', '2')).toBe('update-this');
    expect(compareApi('2', '1')).toBe('update-main');
    expect(compareApi('10', '9')).toBe('update-main');
    expect(compareApi('x', '1')).toBe('update-this');
  });

  it('formatCode và cleanCode', () => {
    expect(formatCode('482913')).toBe('482 913');
    expect(formatCode('48')).toBe('48');
    expect(formatCode('4829')).toBe('482 9');
    expect(cleanCode('482 913')).toBe('482913');
    expect(cleanCode('48-29a13999')).toBe('482913');
  });
});
