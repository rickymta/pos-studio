import { useQuery, useQueryClient } from '@tanstack/react-query';
import { Camera, ImageOff, Images, Star } from 'lucide-react';
import { useState } from 'react';
import type { ChangeEvent, ReactNode } from 'react';
import { useNavigate, useParams } from 'react-router';
import { MobilePage } from '@/app/MobileLayout';
import { RequirePermission } from '@/app/RequirePermission';
import { ConfirmDialog } from '@/components/ConfirmDialog';
import { WriteLockNote } from '@/components/ConnectionBanner';
import { BottomSheet } from '@/components/mobile/BottomSheet';
import type { ScanNext } from '@/components/mobile/CameraScanner';
import { ScanBar } from '@/components/mobile/ScanBar';
import { ProductPicker } from '@/components/ProductPicker';
import type { Product, ProductImage } from '@/features/catalog/productModel';
import { fetchBarcode } from '@/features/mobile/lookup/lookupModel';
import { useWriteLock } from '@/hooks/useWriteLock';
import { ApiError, errorMessage } from '@/lib/api/errors';
import { imageUrl, useApi, useBaseUrl } from '@/lib/api/hooks';
import { prepareUpload } from '@/lib/imageResize';
import { scanFeedback } from '@/lib/scanner/feedback';
import { toast } from '@/lib/toast';
import { vi } from '@/locales/vi';
import { useSession } from '@/stores/session';

const t = vi.mobile.photos;

/** `/photos`: chọn hàng (quét mã hoặc tìm theo tên) để chụp ảnh. */
function PickContent() {
  const api = useApi();
  const qc = useQueryClient();
  const navigate = useNavigate();

  async function onCode(code: string): Promise<ScanNext> {
    try {
      const hit = await fetchBarcode(api, code, qc);
      void navigate(`/photos/${hit.product_id}`);
      return 'stop';
    } catch (e) {
      scanFeedback('error');
      if (e instanceof ApiError && e.code === 'NOT_FOUND') toast.error(t.notFound(code));
      else toast.error(errorMessage(e));
      return 'continue';
    }
  }

  return (
    <MobilePage bottom={<ScanBar onCode={(code) => onCode(code)} />}>
      <div className="space-y-3">
        <p className="px-1 text-slate-600">{t.pickHint}</p>
        <ProductPicker
          mode="lookup"
          size="lg"
          scanner={false}
          onPick={(hit) => void navigate(`/photos/${hit.product_id}`)}
        />
      </div>
    </MobilePage>
  );
}

/** Ảnh đang chạm: xem lớn, đặt làm ảnh đại diện, xoá. */
function ImageSheet({
  product,
  image,
  index,
  canEdit,
  onClose,
  onMakePrimary,
  onRemove,
}: {
  product: Product;
  image: ProductImage;
  index: number;
  canEdit: boolean;
  onClose: () => void;
  onMakePrimary: () => Promise<void>;
  onRemove: () => Promise<void>;
}) {
  const baseUrl = useBaseUrl();
  const locked = useWriteLock();
  const [busy, setBusy] = useState(false);
  const [confirm, setConfirm] = useState(false);

  async function run(action: () => Promise<void>) {
    setBusy(true);
    try {
      await action();
      onClose();
    } finally {
      setBusy(false);
    }
  }

  return (
    <BottomSheet
      open
      onClose={onClose}
      title={t.sheetTitle}
      footer={
        canEdit ? (
          <div className="flex w-full gap-2">
            <button
              type="button"
              onClick={() => setConfirm(true)}
              disabled={busy || locked}
              className="min-h-12 rounded-lg border border-red-300 bg-white px-4 text-red-700 disabled:opacity-50"
            >
              {t.remove}
            </button>
            {index > 0 && (
              <button
                type="button"
                onClick={() => void run(onMakePrimary)}
                disabled={busy || locked}
                className="min-h-12 flex-1 rounded-lg bg-blue-600 text-base font-medium text-white disabled:opacity-50"
              >
                {t.makePrimary}
              </button>
            )}
          </div>
        ) : undefined
      }
    >
      <div className="space-y-3">
        <img
          src={imageUrl(baseUrl, image.id, 'full')}
          alt={t.image(index + 1)}
          className="mx-auto max-h-[55dvh] w-full rounded-lg bg-slate-100 object-contain"
        />
        <p className="text-center text-slate-600">
          {product.name}
          {index === 0 && ` · ${t.primary}`}
        </p>
        {canEdit && <WriteLockNote />}
      </div>
      <ConfirmDialog
        open={confirm}
        title={t.removeTitle}
        body={t.removeBody}
        confirmLabel={t.remove}
        danger
        onConfirm={() => {
          setConfirm(false);
          void run(onRemove);
        }}
        onCancel={() => setConfirm(false)}
      />
    </BottomSheet>
  );
}

/** Nút chọn file dạng nút lớn: `<label>` bọc `<input type="file">` ẩn. */
function FileButton({
  label,
  icon,
  capture,
  multiple,
  disabled,
  primary,
  onFiles,
}: {
  label: string;
  icon: ReactNode;
  capture?: boolean;
  multiple?: boolean;
  disabled: boolean;
  primary?: boolean;
  onFiles: (files: File[]) => void;
}) {
  function onChange(e: ChangeEvent<HTMLInputElement>) {
    const files = [...(e.target.files ?? [])];
    // Chọn lại cùng file vẫn phát `change`.
    e.target.value = '';
    if (files.length > 0) onFiles(files);
  }
  return (
    <label
      aria-disabled={disabled}
      className={`flex min-h-12 flex-1 items-center justify-center gap-2 rounded-lg text-base font-medium ${
        primary ? 'bg-slate-900 text-white' : 'border border-slate-300 bg-white text-slate-800'
      } ${disabled ? 'opacity-50' : 'cursor-pointer active:opacity-80'}`}
    >
      {icon}
      {label}
      <input
        type="file"
        accept="image/*"
        {...(capture ? { capture: 'environment' } : {})}
        multiple={multiple}
        disabled={disabled}
        onChange={onChange}
        className="sr-only"
      />
    </label>
  );
}

/** `/photos/:productId`: lưới ảnh (ảnh đầu là ảnh đại diện), chụp / chọn ảnh, đặt đại diện, xoá. */
function ProductPhotos({ productId }: { productId: string }) {
  const api = useApi();
  const qc = useQueryClient();
  const baseUrl = useBaseUrl();
  const locked = useWriteLock();
  const canEdit = useSession((s) => s.can('product.edit'));
  const key = ['product', productId];
  const base = `/api/v1/products/${productId}`;
  const product = useQuery({ queryKey: key, queryFn: () => api.get<Product>(base) });
  const [progress, setProgress] = useState<{ done: number; total: number } | null>(null);
  const [openId, setOpenId] = useState<string | null>(null);

  function refresh() {
    void qc.invalidateQueries({ queryKey: key });
    void qc.invalidateQueries({ queryKey: ['products'] });
  }

  /**
   * Tải lần lượt từng ảnh (đã thu nhỏ trên máy). Lỗi một ảnh thì báo tên + lý do, ảnh khác vẫn
   * tải. Không tự gửi lại khi lỗi mạng: gửi trùng chỉ thêm một ảnh, người dùng tự xoá được.
   */
  async function upload(files: File[]) {
    if (progress || locked) return;
    let ok = 0;
    setProgress({ done: 0, total: files.length });
    try {
      for (const [i, f] of files.entries()) {
        try {
          const ready = await prepareUpload(f);
          await api.upload<ProductImage>(`${base}/images`, ready);
          ok += 1;
        } catch (e) {
          toast.error(t.fileFailed(f.name, errorMessage(e)));
        }
        setProgress({ done: i + 1, total: files.length });
      }
    } finally {
      setProgress(null);
      refresh();
    }
    if (ok > 0) toast.success(t.uploaded(ok));
  }

  async function makePrimary(images: ProductImage[], id: string) {
    const ids = [id, ...images.map((i) => i.id).filter((x) => x !== id)];
    try {
      await api.put(`${base}/images/order`, { ids });
      toast.success(t.primaryDone);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      refresh();
    }
  }

  async function remove(id: string) {
    try {
      await api.del(`${base}/images/${id}`);
      toast.success(t.removed);
    } catch (e) {
      toast.error(errorMessage(e));
    } finally {
      refresh();
    }
  }

  if (product.isPending) {
    return (
      <MobilePage>
        <p className="text-slate-500">{vi.catalog.common.loading}</p>
      </MobilePage>
    );
  }
  const p = product.data;
  if (!p) {
    return (
      <MobilePage>
        <p className="text-red-600">{errorMessage(product.error)}</p>
      </MobilePage>
    );
  }

  const images = [...p.images].sort((a, b) => a.sort - b.sort);
  const openIndex = images.findIndex((i) => i.id === openId);
  const busy = progress !== null || locked;

  return (
    <MobilePage
      bottom={
        canEdit ? (
          <div className="space-y-2 border-t border-slate-200 bg-white p-3">
            {progress && (
              <div role="status" className="space-y-1">
                <p className="text-slate-600">{t.uploading(progress.done, progress.total)}</p>
                <progress
                  value={progress.done}
                  max={progress.total}
                  aria-label={t.uploading(progress.done, progress.total)}
                  className="h-2 w-full"
                />
              </div>
            )}
            <div className="flex gap-2">
              <FileButton
                label={t.capture}
                icon={<Camera size={20} aria-hidden />}
                capture
                primary
                disabled={busy}
                onFiles={(files) => void upload(files)}
              />
              <FileButton
                label={t.gallery}
                icon={<Images size={20} aria-hidden />}
                multiple
                disabled={busy}
                onFiles={(files) => void upload(files)}
              />
            </div>
          </div>
        ) : undefined
      }
    >
      <div className="space-y-3">
        <section className="rounded-xl bg-white p-3 shadow-sm">
          <h2 className="text-base font-semibold break-words">{p.name}</h2>
          <p className="font-mono text-xs text-slate-500">{p.sku}</p>
          <p className="text-slate-600">{t.count(images.length)}</p>
          {!canEdit && <p className="mt-2 text-slate-500">{t.readOnly}</p>}
        </section>

        {images.length === 0 ? (
          <div className="flex flex-col items-center gap-2 rounded-xl bg-white p-6 text-slate-400 shadow-sm">
            <ImageOff size={32} aria-hidden />
          </div>
        ) : (
          <ul className="grid grid-cols-3 gap-2">
            {images.map((img, i) => (
              <li key={img.id}>
                <button
                  type="button"
                  aria-label={i === 0 ? `${t.image(i + 1)} · ${t.primary}` : t.image(i + 1)}
                  onClick={() => setOpenId(img.id)}
                  className={`relative block aspect-square w-full overflow-hidden rounded-lg bg-slate-100 ${
                    i === 0 ? 'ring-2 ring-blue-600' : ''
                  }`}
                >
                  <img
                    src={imageUrl(baseUrl, img.id, 'thumb')}
                    alt=""
                    className="h-full w-full object-cover"
                  />
                  {i === 0 && (
                    <span className="absolute inset-x-0 bottom-0 flex items-center justify-center gap-1 bg-blue-600/90 py-0.5 text-xs text-white">
                      <Star size={12} aria-hidden />
                      {t.primary}
                    </span>
                  )}
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>

      {openIndex >= 0 && (
        <ImageSheet
          key={images[openIndex]!.id}
          product={p}
          image={images[openIndex]!}
          index={openIndex}
          canEdit={canEdit}
          onClose={() => setOpenId(null)}
          onMakePrimary={() => makePrimary(images, images[openIndex]!.id)}
          onRemove={() => remove(images[openIndex]!.id)}
        />
      )}
    </MobilePage>
  );
}

/** Chọn hàng để chụp ảnh. */
export function PhotoPickPage() {
  return (
    <RequirePermission perm="product.view">
      <PickContent />
    </RequirePermission>
  );
}

/**
 * Ảnh của một hàng trên điện thoại (spec 7.9, A11): chụp bằng camera (`capture`) hoặc chọn từ
 * thư viện, thu nhỏ trên máy rồi tải lên API ảnh sẵn có. Thiếu `product.edit` thì chỉ xem.
 */
export function PhotoPage() {
  const { productId = '' } = useParams();
  return (
    <RequirePermission perm="product.view">
      <ProductPhotos key={productId} productId={productId} />
    </RequirePermission>
  );
}
