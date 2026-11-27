import { useQuery } from '@tanstack/react-query';
import { UserPlus, UserRound, X } from 'lucide-react';
import { useId, useState } from 'react';
import type { KeyboardEvent, Ref } from 'react';
import { inputCls } from '@/components/styles';
import { CustomerDrawer } from '@/features/customers/CustomerDrawer';
import { useDebouncedValue } from '@/hooks/useDebouncedValue';
import { useApi } from '@/lib/api/hooks';
import type { components } from '@/lib/api/schema';
import { formatVnd } from '@/lib/format';
import { vi } from '@/locales/vi';
import type { TabCustomer } from './posModel';

type CustomerPage = components['schemas']['CustomerPage'];

const t = vi.pos.customer;

interface CustomerBoxProps {
  customer: TabCustomer | undefined;
  onChange: (c: TabCustomer | undefined) => void;
  /** Thiếu `partner.view`: không tìm được khách. */
  canView: boolean;
  disabled: boolean;
  inputRef?: Ref<HTMLInputElement>;
  /** Có `partner.edit`: hiện nút tạo nhanh khách mới. */
  canCreate?: boolean;
  /** Mở / đóng ngăn tạo khách (màn bán hàng tắt phím tắt khi đang mở). */
  onDialogChange?: (open: boolean) => void;
}

/** Khung khách hàng: tìm theo số điện thoại (từ 3 số) hoặc tên / mã; ↑ ↓ Enter chọn, Esc xoá. */
export function CustomerBox({
  customer,
  onChange,
  canView,
  disabled,
  inputRef,
  canCreate = false,
  onDialogChange,
}: CustomerBoxProps) {
  const api = useApi();
  const listId = useId();
  const [text, setText] = useState('');
  const [active, setActive] = useState(0);
  const [open, setOpen] = useState(false);
  const [creating, setCreating] = useState<{ name?: string; phone?: string } | null>(null);

  function startCreate() {
    const s = text.trim();
    // Vừa gõ số điện thoại thì điền sẵn vào ô SĐT, không thì vào ô tên.
    setCreating(/^[\d\s.+-]+$/.test(s) ? { phone: s } : { name: s });
    onDialogChange?.(true);
  }

  function endCreate() {
    setCreating(null);
    onDialogChange?.(false);
  }
  const q = useDebouncedValue(text.trim(), 250);
  const search = useQuery({
    queryKey: ['customers', 'pos-search', q],
    queryFn: () => api.get<CustomerPage>('/api/v1/customers', { q, limit: 8 }),
    enabled: canView && q !== '',
    staleTime: 10_000,
  });
  const items = q !== '' && q === text.trim() ? (search.data?.items ?? []) : [];
  const shown = open && text.trim() !== '';
  const idx = Math.min(active, Math.max(items.length - 1, 0));

  function pick(c: (typeof items)[number]) {
    setText('');
    setOpen(false);
    onChange({
      id: c.id,
      code: c.code,
      name: c.name,
      phone: c.phone,
      debt_balance: c.debt_balance,
    });
  }

  function onKeyDown(e: KeyboardEvent<HTMLInputElement>) {
    if (e.key === 'ArrowDown') {
      e.preventDefault();
      setOpen(true);
      setActive(Math.min(idx + 1, Math.max(items.length - 1, 0)));
    } else if (e.key === 'ArrowUp') {
      e.preventDefault();
      setActive(Math.max(idx - 1, 0));
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const it = items[idx];
      if (shown && it) pick(it);
    } else if (e.key === 'Escape' && text !== '') {
      e.preventDefault();
      e.stopPropagation();
      setText('');
      setOpen(false);
    }
  }

  return (
    <section className="space-y-2">
      <h2 className="flex items-center gap-1.5 font-medium text-slate-700">
        <UserRound size={16} />
        {t.title}
        {canCreate && !customer && (
          <button
            type="button"
            aria-label={t.add}
            title={t.add}
            disabled={disabled}
            onClick={startCreate}
            className="ml-auto rounded p-1 text-blue-700 hover:bg-blue-50 disabled:opacity-40"
          >
            <UserPlus size={16} />
          </button>
        )}
      </h2>
      {creating && (
        <CustomerDrawer
          customerId={null}
          initial={creating}
          onClose={endCreate}
          onSaved={(c) => {
            setText('');
            setOpen(false);
            onChange({
              id: c.id,
              code: c.code,
              name: c.name,
              phone: c.phone,
              debt_balance: c.debt_balance,
            });
          }}
        />
      )}
      {customer ? (
        <div className="flex items-start justify-between rounded border border-blue-200 bg-blue-50 px-3 py-2">
          <div>
            <div className="font-medium">{customer.name}</div>
            <div className="text-slate-600">{customer.phone || customer.code}</div>
            {customer.debt_balance !== 0 && (
              <div className="text-sm text-amber-700">
                {t.debt(formatVnd(customer.debt_balance))}
              </div>
            )}
          </div>
          <button
            type="button"
            aria-label={t.clear}
            disabled={disabled}
            onClick={() => onChange(undefined)}
            className="rounded p-1 text-slate-500 hover:bg-blue-100 disabled:opacity-40"
          >
            <X size={16} />
          </button>
        </div>
      ) : (
        <div className="relative">
          <input
            ref={inputRef}
            type="search"
            role="combobox"
            aria-label={t.search}
            aria-expanded={shown && items.length > 0}
            aria-controls={listId}
            placeholder={canView ? t.placeholder : t.noPermission}
            disabled={disabled || !canView}
            value={text}
            onChange={(e) => {
              setText(e.target.value);
              setActive(0);
              setOpen(true);
            }}
            onKeyDown={onKeyDown}
            onFocus={() => setOpen(true)}
            onBlur={() => setOpen(false)}
            className={inputCls}
          />
          {shown && (
            <div className="absolute z-30 mt-1 w-full overflow-hidden rounded border border-slate-200 bg-white shadow-lg">
              {items.length > 0 ? (
                <ul id={listId} role="listbox" aria-label={t.search}>
                  {items.map((c, i) => (
                    <li
                      key={c.id}
                      role="option"
                      aria-selected={i === idx}
                      onMouseDown={(e) => {
                        e.preventDefault();
                        pick(c);
                      }}
                      onMouseEnter={() => setActive(i)}
                      className={`cursor-pointer px-3 py-2 ${i === idx ? 'bg-blue-50' : ''}`}
                    >
                      <div className="font-medium">{c.name}</div>
                      <div className="text-xs text-slate-500">
                        {c.phone} · {c.code}
                        {c.debt_balance !== 0 && ` · ${t.debt(formatVnd(c.debt_balance))}`}
                      </div>
                    </li>
                  ))}
                </ul>
              ) : (
                <p className="px-3 py-2 text-slate-500">
                  {search.isFetching || q !== text.trim() ? t.searching : t.noResults}
                </p>
              )}
            </div>
          )}
        </div>
      )}
    </section>
  );
}
