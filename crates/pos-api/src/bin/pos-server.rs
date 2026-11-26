//! Máy chủ POS Studio chạy độc lập: `pos-server --data-dir <dir> [--port 47615] [--print-openapi]`.

use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;

use pos_api::{ServerConfig, openapi, serve};

const DEFAULT_PORT: u16 = 47615;

struct Args {
    data_dir: Option<PathBuf>,
    port: u16,
    print_openapi: bool,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        data_dir: None,
        port: DEFAULT_PORT,
        print_openapi: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data-dir" => {
                args.data_dir = Some(it.next().ok_or("--data-dir cần một giá trị")?.into());
            }
            "--port" => {
                args.port = it
                    .next()
                    .ok_or("--port cần một giá trị")?
                    .parse()
                    .map_err(|_| "--port phải là số từ 0 đến 65535")?;
            }
            "--print-openapi" => args.print_openapi = true,
            other => return Err(format!("tham số không hợp lệ: {other}")),
        }
    }
    Ok(args)
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!(
                "{e}\nCách dùng: pos-server --data-dir <dir> [--port 47615] [--print-openapi]"
            );
            return ExitCode::from(2);
        }
    };
    if args.print_openapi {
        match serde_json::to_string_pretty(&openapi()) {
            Ok(json) => {
                println!("{json}");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("không sinh được OpenAPI: {e}");
                return ExitCode::FAILURE;
            }
        }
    }
    let Some(data_dir) = args.data_dir else {
        eprintln!("thiếu --data-dir <dir>");
        return ExitCode::from(2);
    };
    let bind = SocketAddr::from((Ipv4Addr::UNSPECIFIED, args.port));
    let handle = match serve(ServerConfig { data_dir, bind }).await {
        Ok(h) => h,
        Err(e) => {
            eprintln!("không khởi động được server: {e}");
            return ExitCode::FAILURE;
        }
    };
    eprintln!("pos-server đang chạy tại http://{}", handle.local_addr);
    if let Err(e) = tokio::signal::ctrl_c().await {
        // Không có console (chạy nền/dịch vụ): không tắt, chạy tới khi bị kết thúc.
        eprintln!("không lắng nghe được Ctrl+C: {e}");
        std::future::pending::<()>().await;
    }
    handle
        .shutdown_and_wait(std::time::Duration::from_secs(5))
        .await;
    ExitCode::SUCCESS
}
