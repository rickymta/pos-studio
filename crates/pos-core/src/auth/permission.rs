//! 30 quyền của hệ thống, khoá chuỗi cố định.

use std::str::FromStr;

use crate::error::CoreError;

macro_rules! permissions {
    ($($variant:ident => $key:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum Permission { $($variant),+ }

        impl Permission {
            pub const ALL: &'static [Permission] = &[$(Permission::$variant),+];

            pub fn as_str(&self) -> &'static str {
                match self { $(Permission::$variant => $key),+ }
            }
        }
    };
}

permissions! {
    ProductView => "product.view",
    ProductEdit => "product.edit",
    ProductDelete => "product.delete",
    ProductViewCost => "product.view_cost",
    ProductEditPrice => "product.edit_price",
    ProductImport => "product.import",
    PurchaseCreate => "purchase.create",
    PurchaseComplete => "purchase.complete",
    PurchaseReturn => "purchase.return",
    PurchaseEditCost => "purchase.edit_cost",
    StocktakeCount => "stocktake.count",
    StocktakeBalance => "stocktake.balance",
    SaleSell => "sale.sell",
    SaleDiscount => "sale.discount",
    SaleSellOutOfStock => "sale.sell_out_of_stock",
    SaleReturn => "sale.return",
    SaleCancel => "sale.cancel",
    SaleCustomerDebt => "sale.customer_debt",
    PartnerView => "partner.view",
    PartnerEdit => "partner.edit",
    PartnerDebt => "partner.debt",
    CashShift => "cash.shift",
    CashViewAllShifts => "cash.view_all_shifts",
    CashEntry => "cash.entry",
    ReportSales => "report.sales",
    ReportProfit => "report.profit",
    SystemSettings => "system.settings",
    SystemUsers => "system.users",
    SystemDevices => "system.devices",
    SystemBackup => "system.backup",
}

impl FromStr for Permission {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Permission::ALL
            .iter()
            .copied()
            .find(|p| p.as_str() == s)
            .ok_or_else(|| CoreError::validation("permission", "quyền không tồn tại"))
    }
}

impl Permission {
    /// Nhãn ngắn tiếng Việt hiển thị trong màn hình phân quyền.
    pub fn label_vi(&self) -> &'static str {
        match self {
            Permission::ProductView => "Xem hàng hoá",
            Permission::ProductEdit => "Thêm, sửa hàng hoá",
            Permission::ProductDelete => "Xoá hàng hoá",
            Permission::ProductViewCost => "Xem giá vốn",
            Permission::ProductEditPrice => "Sửa giá bán",
            Permission::ProductImport => "Nhập hàng hoá từ file",
            Permission::PurchaseCreate => "Tạo phiếu nhập hàng",
            Permission::PurchaseComplete => "Hoàn tất phiếu nhập",
            Permission::PurchaseReturn => "Trả hàng nhà cung cấp",
            Permission::PurchaseEditCost => "Sửa giá nhập",
            Permission::StocktakeCount => "Kiểm kho",
            Permission::StocktakeBalance => "Cân bằng kho",
            Permission::SaleSell => "Bán hàng",
            Permission::SaleDiscount => "Giảm giá",
            Permission::SaleSellOutOfStock => "Bán khi hết hàng",
            Permission::SaleReturn => "Khách trả hàng",
            Permission::SaleCancel => "Huỷ hoá đơn",
            Permission::SaleCustomerDebt => "Bán nợ khách hàng",
            Permission::PartnerView => "Xem khách hàng, nhà cung cấp",
            Permission::PartnerEdit => "Sửa khách hàng, nhà cung cấp",
            Permission::PartnerDebt => "Quản lý công nợ",
            Permission::CashShift => "Mở, đóng ca bán",
            Permission::CashViewAllShifts => "Xem mọi ca bán",
            Permission::CashEntry => "Thu chi tiền mặt",
            Permission::ReportSales => "Xem báo cáo doanh thu",
            Permission::ReportProfit => "Xem báo cáo lợi nhuận",
            Permission::SystemSettings => "Cài đặt hệ thống",
            Permission::SystemUsers => "Quản lý người dùng, vai trò",
            Permission::SystemDevices => "Quản lý thiết bị",
            Permission::SystemBackup => "Sao lưu, phục hồi",
        }
    }
}
