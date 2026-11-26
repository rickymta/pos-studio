import { useQueryClient } from '@tanstack/react-query';
import { ChevronLeft, ChevronRight, Trash2, Upload } from 'lucide-react';
import { useRef, useState } from 'react';
import type { DragEvent } from 'react';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { useApi, useBaseUrl, imageUrl } from '@/lib/api/hooks';
import { errorMessage } from '@/lib/api/errors';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import type { Product, ProductImage } from './productModel';

const t = vi.catalog.images;
const MAX_BYTES = 10 * 1024 * 1024;

export function ImagesTab({ product, canEdit }: { product: Product; canEdit: boolean }) {
  const api = useApi();
  const baseUrl = useBaseUrl();
  const qc = useQueryClient();
  const fileInput = useRef<HTMLInputElement>(null);
  const [busy, setBusy] = useState(false);
  const [dragId, setDragId] = useState<string | null>(null);
  const [over, setOver] = useState(false);
  const [toDelete, setToDelete] = useState<ProductImage | null>(null);

  const images = [...product.images].sort((a, b) => a.sort - b.sort);
  const productKey = ['product', product.id];
  const base = `/api/v1/products/${product.id}`;

  function refresh() {
    void qc.invalidateQueries({ queryKey: productKey });
    void qc.invalidateQueries({ queryKey: ['products'] });
  }

  async function upload(files: File[]) {
    const ok: File[] = [];
    for (const f of files) {
      if (!f.type.startsWith('image/')) toast.error(t.notImage(f.name));
      else if (f.size > MAX_BYTES) toast.error(t.tooLarge(f.name));
      else ok.push(f);
    }
    if (ok.length === 0) return;
    setBusy(true);
    try {
      for (const f of ok) {
        try {
          await api.upload<ProductImage>(`${base}/images`, f);
        } catch (e) {
          toast.error(errorMessage(e));
        }
      }
    } finally {
      setBusy(false);
      refresh();
    }
  }

  async function reorder(ids: string[]) {
    const prev = product;
    const sorted = ids.map((id, i) => ({
      ...images.find((x) => x.id === id)!,
      sort: i,
      is_primary: i === 0,
    }));
    qc.setQueryData<Product>(productKey, {
      ...prev,
      images: sorted,
      primary_image_id: ids[0] ?? null,
    });
    try {
      await api.put(`${base}/images/order`, { ids });
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      refresh();
    }
  }

  function move(id: string, to: number) {
    const ids = images.map((i) => i.id).filter((x) => x !== id);
    ids.splice(Math.max(0, Math.min(ids.length, to)), 0, id);
    void reorder(ids);
  }

  async function remove(img: ProductImage) {
    setToDelete(null);
    try {
      await api.del(`${base}/images/${img.id}`);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      refresh();
    }
  }

  function onDropFiles(e: DragEvent) {
    e.preventDefault();
    setOver(false);
    const files = [...e.dataTransfer.files];
    if (files.length > 0 && canEdit) void upload(files);
  }

  return (
    <div className="space-y-3">
      {canEdit && (
        <div
          onDragOver={(e) => {
            if (e.dataTransfer.types.includes('Files')) {
              e.preventDefault();
              setOver(true);
            }
          }}
          onDragLeave={() => setOver(false)}
          onDrop={onDropFiles}
          className={`flex flex-col items-center gap-1 rounded border-2 border-dashed px-4 py-6 text-center ${
            over ? 'border-blue-500 bg-blue-50' : 'border-slate-300 bg-slate-50'
          }`}
        >
          <Upload size={20} className="text-slate-400" />
          <p>
            {t.drop}{' '}
            <button
              type="button"
              onClick={() => fileInput.current?.click()}
              className="text-blue-600 underline"
            >
              {t.choose}
            </button>
          </p>
          <p className="text-xs text-slate-500">{t.hint}</p>
          {busy && <p className="text-xs text-slate-500">{t.uploading}</p>}
          <input
            ref={fileInput}
            type="file"
            accept="image/jpeg,image/png,image/webp"
            multiple
            hidden
            data-testid="image-file-input"
            onChange={(e) => {
              const files = [...(e.target.files ?? [])];
              e.target.value = '';
              if (files.length > 0) void upload(files);
            }}
          />
        </div>
      )}

      {images.length === 0 ? (
        <p className="text-slate-500">{t.empty}</p>
      ) : (
        <ul className="grid grid-cols-[repeat(auto-fill,minmax(8rem,1fr))] gap-3">
          {images.map((img, i) => (
            <li
              key={img.id}
              draggable={canEdit}
              onDragStart={() => setDragId(img.id)}
              onDragEnd={() => setDragId(null)}
              onDragOver={(e) => {
                if (dragId && dragId !== img.id) e.preventDefault();
              }}
              onDrop={(e) => {
                if (!dragId || dragId === img.id) return;
                e.preventDefault();
                e.stopPropagation();
                move(dragId, i);
                setDragId(null);
              }}
              className={`relative overflow-hidden rounded border bg-white ${
                i === 0 ? 'border-blue-500' : 'border-slate-200'
              } ${dragId === img.id ? 'opacity-50' : ''}`}
            >
              <img
                src={imageUrl(baseUrl, img.id, 'thumb')}
                alt=""
                draggable={false}
                className="aspect-square w-full object-cover"
              />
              {i === 0 && (
                <span className="absolute top-1 left-1 rounded bg-blue-600 px-1.5 py-0.5 text-xs text-white">
                  {t.primary}
                </span>
              )}
              {canEdit && (
                <div className="flex items-center justify-between border-t border-slate-100 px-1 py-0.5">
                  <button
                    type="button"
                    aria-label={t.moveLeft}
                    title={t.moveLeft}
                    disabled={i === 0}
                    onClick={() => move(img.id, i - 1)}
                    className="rounded p-1 hover:bg-slate-100 disabled:opacity-30"
                  >
                    <ChevronLeft size={14} />
                  </button>
                  <button
                    type="button"
                    aria-label={t.remove}
                    title={t.remove}
                    onClick={() => setToDelete(img)}
                    className="rounded p-1 text-red-600 hover:bg-red-50"
                  >
                    <Trash2 size={14} />
                  </button>
                  <button
                    type="button"
                    aria-label={t.moveRight}
                    title={t.moveRight}
                    disabled={i === images.length - 1}
                    onClick={() => move(img.id, i + 1)}
                    className="rounded p-1 hover:bg-slate-100 disabled:opacity-30"
                  >
                    <ChevronRight size={14} />
                  </button>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}

      <ConfirmDialog
        open={toDelete !== null}
        title={t.remove}
        danger
        confirmLabel={vi.catalog.common.delete}
        onConfirm={() => toDelete && void remove(toDelete)}
        onCancel={() => setToDelete(null)}
      />
    </div>
  );
}
