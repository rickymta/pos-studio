import { vi as locale } from '@/locales/vi';
import { hitOf } from './pos.fixtures';
import { MAX_TABS, POS_STORAGE_KEY, activeTab, freshPosState, usePosStore } from './posStore';

const V7 = /^[0-9a-f]{8}-[0-9a-f]{4}-7[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/;

const s = () => usePosStore.getState();

beforeEach(() => usePosStore.setState(freshPosState()));

describe('posStore', () => {
  it('tab mới có id UUID v7; tối đa 20 tab; đóng tab cuối thì còn một tab trống', () => {
    expect(s().tabs).toHaveLength(1);
    expect(activeTab(s()).id).toMatch(V7);
    for (let i = 1; i < MAX_TABS; i++) expect(s().newTab()).toBe(true);
    expect(s().tabs).toHaveLength(MAX_TABS);
    expect(s().newTab()).toBe(false);
    expect(new Set(s().tabs.map((t) => t.id)).size).toBe(MAX_TABS);
    for (const t of [...s().tabs]) s().closeTab(t.id);
    expect(s().tabs).toHaveLength(1);
    expect(activeTab(s()).lines).toEqual([]);
  });

  it('quét cùng mã hai lần cộng SL; mã cân luôn là dòng riêng; tab submit=unknown từ chối updateLine', () => {
    s().addLookup(hitOf());
    s().addLookup(hitOf({ sellable_qty_milli: 49000 }));
    let t = activeTab(s());
    expect(t.lines).toHaveLength(1);
    expect(t.lines[0]).toMatchObject({ qty_milli: 2000, sellable_milli: 49000, unit_price: 10000 });

    // Cùng hàng, đơn vị khác → dòng mới.
    const thung = {
      unit_id: 'u2',
      name: 'thùng',
      factor_milli: 24000,
      sale_price: 220000,
      is_default_sale: false,
    };
    s().addLookup(hitOf({ unit: thung }));
    expect(activeTab(s()).lines).toHaveLength(2);

    const kg = {
      unit_id: 'k1',
      name: 'kg',
      factor_milli: 1000,
      sale_price: 100000,
      is_default_sale: true,
    };
    const meat = hitOf({
      product_id: 'p9',
      name: 'Thịt',
      is_weighed: true,
      unit: kg,
      units: [kg],
      scale: { code: '2000123012345', qty_milli: 1234, amount: null },
    });
    s().addLookup(meat);
    s().addLookup(meat);
    t = activeTab(s());
    expect(t.lines).toHaveLength(4);
    expect(t.lines[3]).toMatchObject({ qty_milli: 1234, scale_code: '2000123012345' });
    expect(t.lines[2]!.key).not.toBe(t.lines[3]!.key);

    // Tem ghi giá: thành tiền cố định.
    s().addLookup(
      hitOf({ ...meat, scale: { code: '2100123050000', qty_milli: 500, amount: 50000 } }),
    );
    expect(activeTab(s()).lines[4]).toMatchObject({ fixed_total: 50000, qty_milli: 500 });

    const key = activeTab(s()).lines[0]!.key;
    s().markSending(t.id, { id: t.id, lines: [], paid_cash: 0, paid_transfer: 0 });
    s().markUnknown(t.id);
    expect(s().updateLine(key, { qty_milli: 9000 })).toBe(false);
    expect(s().removeLine(key)).toBe(false);
    expect(s().addLookup(hitOf())).toBeNull();
    expect(s().setDiscount({ kind: 'amount', value: 1 })).toBe(false);
    expect(activeTab(s()).lines[0]!.qty_milli).toBe(2000);
    expect(activeTab(s()).pendingBody?.id).toBe(t.id);
    s().markIdle(t.id);
    expect(s().updateLine(key, { qty_milli: 9000 })).toBe(true);
    expect(activeTab(s()).lines[0]!.qty_milli).toBe(9000);
    expect(activeTab(s()).pendingBody).toBeUndefined();
  });

  it('đổi đơn vị đặt lại giá theo đơn vị; sửa dòng xoá lỗi dòng', () => {
    const thung = {
      unit_id: 'u2',
      name: 'thùng',
      factor_milli: 24000,
      sale_price: 220000,
      is_default_sale: false,
    };
    const key = s().addLookup(hitOf({ units: [hitOf().unit, thung] }))!;
    s().setLineErrors({ p1: 'thiếu hàng' });
    expect(activeTab(s()).lines[0]!.error).toBe('thiếu hàng');
    s().setUnit(key, 'u2');
    expect(activeTab(s()).lines[0]).toMatchObject({
      unit_id: 'u2',
      unit_name: 'thùng',
      factor_milli: 24000,
      list_price: 220000,
      unit_price: 220000,
      error: undefined,
    });
  });

  it('switchTo theo vị trí; tab còn sau khi khởi động lại (localStorage)', async () => {
    s().addLookup(hitOf());
    const first = activeTab(s()).id;
    s().newTab();
    expect(activeTab(s()).id).not.toBe(first);
    s().switchTo(1);
    expect(activeTab(s()).id).toBe(first);
    s().switchTo(9); // không có tab 9: giữ nguyên
    expect(activeTab(s()).id).toBe(first);

    const raw = localStorage.getItem(POS_STORAGE_KEY);
    expect(raw).toContain(first);
    // "Khởi động lại": bộ nhớ trong mất, localStorage còn.
    usePosStore.setState(freshPosState());
    localStorage.setItem(POS_STORAGE_KEY, raw!);
    await usePosStore.persist.rehydrate();
    expect(s().tabs).toHaveLength(2);
    expect(activeTab(s()).id).toBe(first);
    expect(activeTab(s()).lines[0]!.qty_milli).toBe(1000);
  });

  it('đang gửi lúc tắt máy thì khởi động lại thành "chưa rõ", giữ nguyên body', async () => {
    const t = activeTab(s());
    const body = { id: t.id, lines: [], paid_cash: 1, paid_transfer: 0 };
    s().markSending(t.id, body);
    const raw = localStorage.getItem(POS_STORAGE_KEY)!;
    usePosStore.setState(freshPosState());
    localStorage.setItem(POS_STORAGE_KEY, raw);
    await usePosStore.persist.rehydrate();
    expect(activeTab(s())).toMatchObject({
      id: t.id,
      submit: 'unknown',
      pendingBody: body,
      wasUnknown: true,
    });
  });

  it('quét lại hàng đang có trong hoá đơn chờ lấy giá bán mới; đơn giá đã sửa tay thì giữ', () => {
    const lon = (price: number) => ({ ...hitOf().unit, sale_price: price });
    const key = s().addLookup(hitOf())!;
    s().addLookup(hitOf({ unit: lon(12000), units: [lon(12000)] }));
    expect(activeTab(s()).lines[0]).toMatchObject({
      key,
      qty_milli: 2000,
      list_price: 12000,
      unit_price: 12000,
    });
    // Đơn giá đã sửa tay (khác giá bán cũ): chỉ cập nhật giá bán.
    s().updateLine(key, { unit_price: 9000 });
    s().addLookup(hitOf({ unit: lon(13000), units: [lon(13000)] }));
    expect(activeTab(s()).lines[0]).toMatchObject({
      qty_milli: 3000,
      list_price: 13000,
      unit_price: 9000,
    });
  });

  it('refreshPrices cập nhật giá dòng (kể cả khi tab đang khoá) và ghi chú giá cũ', () => {
    const lon = { ...hitOf().unit, sale_price: 15000 };
    const a = s().addLookup(hitOf())!;
    const b = s().addLookup(hitOf({ product_id: 'p2', name: 'Pepsi' }))!;
    const t = activeTab(s());
    s().markSending(t.id, { id: t.id, lines: [], paid_cash: 0, paid_transfer: 0 });
    const changed = s().refreshPrices(t.id, {
      [a]: hitOf({ unit: lon, units: [lon], sellable_qty_milli: 7000 }),
      [b]: 'Hàng ngừng bán',
    });
    expect(changed).toBe(1);
    const [la, lb] = activeTab(s()).lines;
    expect(la).toMatchObject({ list_price: 15000, unit_price: 15000, sellable_milli: 7000 });
    expect(la!.error).toBe(locale.pos.priceChangedLine('10.000đ', '15.000đ'));
    expect(lb).toMatchObject({ list_price: 10000, error: 'Hàng ngừng bán' });
    // markIdle sau khi thanh toán lại được phép bỏ cờ "đã từng chưa rõ".
    s().markUnknown(t.id);
    expect(activeTab(s()).wasUnknown).toBe(true);
    s().markIdle(t.id);
    expect(activeTab(s()).wasUnknown).toBeUndefined();
  });
});
