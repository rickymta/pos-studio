//! Lõi nghiệp vụ của POS Studio: CSDL SQLite, ID, HLC, lỗi, phân quyền.

pub mod audit;
pub mod auth;
pub mod backup;
pub mod cash;
pub mod catalog;
pub mod db;
pub mod error;
pub mod events;
pub mod hlc;
pub mod ids;
pub mod import;
pub mod integrity;
pub mod inventory;
pub mod purchasing;
pub mod replica;
pub mod reports;
pub mod requests;
pub mod sales;
pub mod stocktake;
pub mod store;
#[cfg(feature = "testing")]
pub mod testing;
pub mod text;
