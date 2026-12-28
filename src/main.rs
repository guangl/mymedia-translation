use provider::Model;
use reqwest::{Client, ClientBuilder, redirect::Policy};
use std::{env, io, process::ExitCode};
use tokio::{net::TcpListener, signal};

connectrpc::include_generated!();
mod error;
mod provider;
#[cfg(test)]
#[path = "../tests/unit/tests.rs"]
mod tests;
mod translate;

#[tokio::main]
async fn main() -> ExitCode {
    if let Some(arg) = env::args_os().nth(1) {
        if arg == "--version" {
            println!("mymedia-translation {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        eprintln!(
            "不支持该启动参数。请通过环境变量配置服务并直接运行 mymedia-translation，或使用 --version 查看版本。"
        );
        return ExitCode::FAILURE;
    }
    tracing_subscriber::fmt::init();
    if let Err(message) = run().await {
        eprintln!("翻译服务启动或运行失败。{message}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

struct Settings {
    model: Model,
    token: String,
    address: String,
}

impl Settings {
    fn read(get: impl Fn(&str) -> Option<String>) -> Result<Self, String> {
        let credential = |key: &str| {
            let value = get(key).unwrap_or_default();
            if value.is_empty() || !value.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(format!(
                    "{key} 缺失或格式错误。请在翻译服务环境中设置不含空白的可打印 ASCII 凭据，重新启动服务。"
                ));
            }
            Ok(value)
        };
        let key = credential("MYMEDIA_DEEPSEEK_API_KEY")?;
        let token = credential("MYMEDIA_TRANSLATION_TOKEN")?;
        if key == token {
            return Err("模型密钥与访问令牌不能共用。请为 MYMEDIA_TRANSLATION_TOKEN 生成独立随机值，并同步更新客户端。".into());
        }
        let name = get("MYMEDIA_DEEPSEEK_MODEL").unwrap_or_default();
        let model = Model::deepseek(key, name.trim().to_owned());
        #[cfg(debug_assertions)]
        let model = model.with_test_port(get("MYMEDIA_DEEPSEEK_TEST_PORT"));
        Ok(Self {
            model,
            token,
            address: get("MYMEDIA_BIND").unwrap_or_else(|| "127.0.0.1:8788".into()),
        })
    }
}

fn model_client(builder: ClientBuilder) -> Result<Client, &'static str> {
    builder
        .redirect(Policy::none())
        .build()
        .map_err(|_| "无法初始化模型连接。请检查系统证书和网络配置后重启。")
}

fn bind_error(error: io::Error) -> &'static str {
    match error.kind() {
        io::ErrorKind::AddrInUse => {
            "端口已被占用。请停止旧进程，或更改 MYMEDIA_BIND 和调用方地址。"
        }
        io::ErrorKind::PermissionDenied => {
            "无权绑定该端口。请为 MYMEDIA_BIND 选择有权限的非特权端口。"
        }
        _ => "无法监听 MYMEDIA_BIND。请检查本机地址和端口，示例 127.0.0.1:8788。",
    }
}

fn address_error(_: io::Error) -> &'static str {
    "无法读取监听地址。请检查网络接口后重启。"
}

fn serve_error(_: io::Error) -> String {
    "翻译服务异常停止。请检查监听端口、网络和系统资源后重启。".into()
}

async fn run() -> Result<(), String> {
    let settings = Settings::read(|key| env::var(key).ok())?;
    let client = model_client(Client::builder())?;
    let listener = TcpListener::bind(settings.address.trim())
        .await
        .map_err(bind_error)?;
    let bound = listener.local_addr().map_err(address_error)?;
    tracing::info!(address=%bound, version=env!("CARGO_PKG_VERSION"), "翻译服务已启动");
    axum::serve(
        listener,
        translate::router(settings.model, client, &settings.token),
    )
    .with_graceful_shutdown(shutdown())
    .await
    .map_err(serve_error)
}

async fn shutdown() {
    #[cfg(unix)]
    wait_for_signal(
        signal::unix::signal(signal::unix::SignalKind::terminate()),
        signal::ctrl_c(),
    )
    .await;

    #[cfg(not(unix))]
    let _ = signal::ctrl_c().await;
}

#[cfg(unix)]
async fn wait_for_signal(
    terminate: io::Result<signal::unix::Signal>,
    interrupt: impl Future<Output = io::Result<()>>,
) {
    if let Ok(mut term) = terminate {
        tokio::select! {
            _ = interrupt => {},
            _ = term.recv() => {},
        }
        return;
    }
    let _ = interrupt.await;
}
