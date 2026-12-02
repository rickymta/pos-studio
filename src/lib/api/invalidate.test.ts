import { QueryClient, QueryObserver } from '@tanstack/react-query';
import { invalidateAll } from './invalidate';

describe('invalidateAll', () => {
  it('nối lại / resync: query thường tải lại ngay, báo cáo (key bị động) chỉ bị đánh dấu cũ (T13)', async () => {
    const qc = new QueryClient();
    const fetched: string[] = [];
    // Query có người theo dõi (đang hiện trên màn hình): invalidate mặc định sẽ tải lại ngay.
    const unsubs = ['products', 'report'].map((key) =>
      new QueryObserver(qc, {
        queryKey: [key, 'x'],
        queryFn: () => {
          fetched.push(key);
          return Promise.resolve(key);
        },
        staleTime: Infinity,
      }).subscribe(() => {}),
    );
    await vi.waitFor(() => {
      expect(qc.getQueryData(['products', 'x'])).toBe('products');
      expect(qc.getQueryData(['report', 'x'])).toBe('report');
    });
    fetched.length = 0;

    invalidateAll(qc);
    await vi.waitFor(() => expect(fetched).toEqual(['products']));
    await new Promise((res) => setTimeout(res, 20));
    expect(fetched).toEqual(['products']);
    expect(qc.getQueryState(['report', 'x'])?.isInvalidated).toBe(true);
    expect(qc.getQueryState(['products', 'x'])?.isInvalidated).toBe(false);
    unsubs.forEach((u) => u());
    qc.clear();
  });
});
