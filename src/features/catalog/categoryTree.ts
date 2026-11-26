import type { Category } from './productModel';

export interface CategoryNode {
  category: Category;
  depth: number;
}

const bySortThenName = (a: Category, b: Category) =>
  a.sort - b.sort || a.name.localeCompare(b.name, 'vi');

/** Làm phẳng danh mục theo thứ tự cây (cha trước con); danh mục mồ côi coi như gốc. */
export function flattenCategories(categories: Category[]): CategoryNode[] {
  const ids = new Set(categories.map((c) => c.id));
  const children = new Map<string | null, Category[]>();
  for (const c of categories) {
    const parent = c.parent_id && ids.has(c.parent_id) ? c.parent_id : null;
    children.set(parent, [...(children.get(parent) ?? []), c]);
  }
  const out: CategoryNode[] = [];
  const walk = (parent: string | null, depth: number) => {
    for (const c of (children.get(parent) ?? []).sort(bySortThenName)) {
      out.push({ category: c, depth });
      walk(c.id, depth + 1);
    }
  };
  walk(null, 0);
  return out;
}
