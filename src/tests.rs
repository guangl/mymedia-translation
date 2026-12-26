#[cfg(unix)]
use super::wait_for_signal;
use super::{Settings, address_error, bind_error, model_client, serve_error};
use reqwest::Client;
#[cfg(unix)]
use std::future::ready;
use std::io;
use tokio::net::TcpListener;
#[cfg(unix)]
use tokio::signal::unix::{SignalKind, signal};

fn settings(key: &str, token: &str) -> Result<Settings, String> {
    Settings::read(|name| match name {
        "MYMEDIA_DEEPSEEK_API_KEY" => Some(key.into()),
        "MYMEDIA_TRANSLATION_TOKEN" => Some(token.into()),
        _ => None,
    })
}

#[test]
fn defaults_to_loopback_and_trims_configured_model() {
    let defaults = settings("provider", "client").unwrap();
    assert_eq!(defaults.address, "127.0.0.1:8788");
    assert_eq!(defaults.token, "client");
    assert_eq!(defaults.model.model, "deepseek-flash");

    let configured = Settings::read(|name| {
        Some(
            match name {
                "MYMEDIA_DEEPSEEK_API_KEY" => "provider",
                "MYMEDIA_TRANSLATION_TOKEN" => "client",
                "MYMEDIA_DEEPSEEK_MODEL" => " custom-model ",
                "MYMEDIA_BIND" => "127.0.0.1:8888",
                "MYMEDIA_DEEPSEEK_TEST_PORT" => " 7890 ",
                _ => panic!("unknown setting {name}"),
            }
            .into(),
        )
    })
    .unwrap();
    assert_eq!(configured.model.model, "custom-model");
    assert_eq!(configured.address, "127.0.0.1:8888");
    assert_eq!(defaults.model.endpoint.host_str(), Some("api.deepseek.com"));
    assert_eq!(defaults.model.api_key, "provider");
    #[cfg(debug_assertions)]
    {
        assert_eq!(
            configured.model.endpoint.as_str(),
            "http://127.0.0.1:7890/chat/completions"
        );
        assert_eq!(configured.model.api_key, "fixture");
    }
}

#[test]
fn rejects_invalid_or_reused_credentials_without_disclosing_them() {
    for (key, token, hint) in [
        ("", "client", "MYMEDIA_DEEPSEEK_API_KEY"),
        ("provider\nsecret", "client", "MYMEDIA_DEEPSEEK_API_KEY"),
        ("provider", "client secret", "MYMEDIA_TRANSLATION_TOKEN"),
        ("provider", "中文secret", "MYMEDIA_TRANSLATION_TOKEN"),
        ("same-secret", "same-secret", "不能共用"),
    ] {
        let message = settings(key, token).err().expect("invalid credentials");
        assert!(message.contains(hint));
        assert!(!message.contains("secret"));
    }
}

#[tokio::test]
async fn reports_client_and_listener_failures_with_recovery_steps() {
    let invalid = Client::builder().user_agent("bad\nheader");
    let message = model_client(invalid).unwrap_err();
    assert!(message.contains("系统证书和网络配置"));
    assert!(!message.contains("header"));

    let occupied = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let error = TcpListener::bind(occupied.local_addr().unwrap())
        .await
        .unwrap_err();
    assert!(bind_error(error).contains("停止旧进程"));
    let invalid = TcpListener::bind("127.0.0.1:not-a-port").await.unwrap_err();
    assert!(bind_error(invalid).contains("127.0.0.1:8788"));
    assert!(bind_error(io::ErrorKind::PermissionDenied.into()).contains("非特权端口"));
    assert!(address_error(io::Error::other("private")).contains("检查网络接口"));
    assert!(serve_error(io::Error::other("private")).contains("检查监听端口"));
}

#[cfg(unix)]
#[tokio::test]
async fn interrupt_stops_service_even_if_termination_signal_registration_fails() {
    let term = signal(SignalKind::terminate()).unwrap();
    wait_for_signal(Ok(term), ready(Ok(()))).await;
    wait_for_signal(Err(io::ErrorKind::PermissionDenied.into()), ready(Ok(()))).await;
}
