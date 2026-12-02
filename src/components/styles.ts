export const inputCls =
  'w-full rounded border border-slate-300 bg-white px-2 py-1.5 outline-none focus:border-blue-500 focus:ring-1 focus:ring-blue-500 disabled:bg-slate-100 disabled:text-slate-500';

/** Như `inputCls` nhưng không giãn hết chiều ngang (đặt độ rộng riêng, vd. `w-40`). */
export const inlineInputCls = inputCls.replace('w-full ', '');

export const inputErrCls = 'border-red-500 focus:border-red-500 focus:ring-red-500';

export const btnPrimary =
  'rounded bg-blue-600 px-4 py-1.5 font-medium text-white hover:bg-blue-700 disabled:opacity-50';

export const btnSecondary =
  'rounded border border-slate-300 bg-white px-3 py-1.5 hover:bg-slate-50 disabled:opacity-50';
