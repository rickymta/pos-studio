//! `shutdown_and_wait` phải nhả DB để server mới mở lại được cùng thư mục dữ liệu.

use std::net::SocketAddr;
use std::time::Duration;

use pos_api::{ServerConfig, serve};

#[tokio::test]
async fn serve_again_on_same_data_dir_after_shutdown_and_wait() {
    let dir = tempfile::tempdir().unwrap();
    let bind: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let config = ServerConfig {
        data_dir: dir.path().to_path_buf(),
        bind,
    };

    let first = serve(config.clone()).await.unwrap();
    first.shutdown_and_wait(Duration::from_secs(5)).await;

    let second = serve(config).await.expect("mở lại cùng data_dir");
    second.shutdown_and_wait(Duration::from_secs(5)).await;
}
