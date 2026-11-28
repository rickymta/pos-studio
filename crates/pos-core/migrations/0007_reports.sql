-- 0007: Chỉ mục cho báo cáo (M6). Chỉ thêm chỉ mục: không bảng, không cột.
-- `invoices_created_idx`, `sale_returns_created_idx`, `shifts_opened_at_idx` đã có từ 0004.

-- Chỉ mục phủ cho mọi báo cáo bán: nối từ hoá đơn (theo `invoice_id`) mà không đọc bảng dòng.
CREATE INDEX invoice_lines_report_idx ON invoice_lines(
    invoice_id, product_id, base_qty_milli, line_total, discount, alloc_discount, net_total,
    cost_value);

CREATE INDEX sale_return_lines_report_idx ON sale_return_lines(
    return_id, product_id, base_qty_milli, amount, cost_value);

-- Xuất nhập tồn và công nợ theo kỳ tính ngược từ số dư: chỉ quét sổ từ đầu kỳ tới nay.
CREATE INDEX stock_ledger_created_idx ON stock_ledger(created_at);
CREATE INDEX customer_debt_ledger_created_idx ON customer_debt_ledger(created_at);
CREATE INDEX supplier_debt_ledger_created_idx ON supplier_debt_ledger(created_at);
